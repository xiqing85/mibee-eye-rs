use async_trait::async_trait;
use reqwest::Client;
use std::fmt;
use std::time::{Duration, SystemTime};
use tokio::time::sleep;

use super::{
    retention_from_env, timestamp_from_key, Segment, StorageBackend, StorageError, StoredSegment,
    StoredSegmentInfo,
};

/// Maximum retry attempts for HTTP operations.
const MAX_RETRIES: u32 = 3;
/// Base delay for exponential backoff (milliseconds).
const BASE_RETRY_MS: u64 = 500;

/// WebDAV storage backend.
///
/// Stores segments by issuing HTTP PUT requests to a WebDAV server.
/// Credentials are read from environment variables (never from config files):
///
/// | Variable | Required | Description |
/// |---|---|---|
/// | `WEBDAV_URL` | Yes | Base URL of the WebDAV server (e.g. `https://example.com/dav/`) |
/// | `WEBDAV_USERNAME` | Yes | WebDAV authentication username |
/// | `WEBDAV_PASSWORD` | Yes | WebDAV authentication password |
pub struct WebdavStorage {
    client: Client,
    base_url: String,
    username: String,
    password: String,
    /// Remote retention used by `cleanup_expired` (`WEBDAV_RETENTION_DAYS`).
    retention: Duration,
}

// Debug never includes the password.
impl fmt::Debug for WebdavStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebdavStorage")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

impl WebdavStorage {
    /// Create a new `WebdavStorage` from environment variables.
    ///
    /// # Errors
    ///
    /// Returns `StorageError::Config` if any required env var is missing or the
    /// URL cannot be parsed.
    pub fn from_env() -> Result<Self, StorageError> {
        let base_url = std::env::var("WEBDAV_URL")
            .map_err(|_| StorageError::Config("WEBDAV_URL not set".into()))?;
        let username = std::env::var("WEBDAV_USERNAME")
            .map_err(|_| StorageError::Config("WEBDAV_USERNAME not set".into()))?;
        let password = std::env::var("WEBDAV_PASSWORD")
            .map_err(|_| StorageError::Config("WEBDAV_PASSWORD not set".into()))?;

        // Validate URL is parseable
        reqwest::Url::parse(&base_url)
            .map_err(|e| StorageError::Config(format!("invalid WEBDAV_URL: {e}")))?;

        Ok(Self {
            client: Client::new(),
            base_url,
            username,
            password,
            retention: retention_from_env("WEBDAV_RETENTION_DAYS"),
        })
    }

    /// Build the full URL for a given storage key.
    fn build_url(&self, key: &str) -> String {
        let base = self.base_url.trim_end_matches('/');
        format!("{base}/{key}")
    }

    /// Build a storage key from a segment's metadata.
    fn build_key(start_time: SystemTime, sequence_num: u64) -> String {
        let millis = start_time
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        format!("{millis}_{sequence_num:05}.m4v")
    }
}

#[async_trait]
impl StorageBackend for WebdavStorage {
    async fn save(&self, segment: &Segment) -> Result<StoredSegment, StorageError> {
        let key = Self::build_key(segment.start_time, segment.sequence_num);
        let url = self.build_url(&key);
        let data = segment.data.clone();

        let mut last_err = None;
        for attempt in 0..MAX_RETRIES {
            let result = self
                .client
                .put(&url)
                .basic_auth(&self.username, Some(&self.password))
                .body(data.clone())
                .send()
                .await;

            match result {
                Ok(resp) if resp.status().is_success() => {
                    return Ok(StoredSegment {
                        id: key,
                        path: url,
                        size_bytes: segment.data.len() as u64,
                    });
                }
                Ok(resp) => {
                    last_err = Some(StorageError::Io(std::io::Error::other(format!(
                        "WebDAV PUT returned HTTP {}",
                        resp.status()
                    ))));
                }
                Err(e) => {
                    last_err = Some(StorageError::Io(std::io::Error::other(format!(
                        "WebDAV request failed: {e}"
                    ))));
                }
            }

            if attempt + 1 < MAX_RETRIES {
                sleep(Duration::from_millis(BASE_RETRY_MS * 2u64.pow(attempt))).await;
            }
        }

        Err(last_err.unwrap_or_else(|| {
            StorageError::Io(std::io::Error::other("WebDAV save failed after retries"))
        }))
    }

    async fn list(&self) -> Result<Vec<StoredSegmentInfo>, StorageError> {
        let url = format!("{}/", self.base_url.trim_end_matches('/'));
        let method = reqwest::Method::from_bytes(b"PROPFIND")
            .map_err(|e| StorageError::Config(format!("invalid PROPFIND method: {e}")))?;
        let resp = self
            .client
            .request(method, &url)
            .basic_auth(&self.username, Some(&self.password))
            .header("Depth", "1")
            .send()
            .await
            .map_err(|e| {
                StorageError::Io(std::io::Error::other(format!(
                    "WebDAV PROPFIND failed: {e}"
                )))
            })?;
        if !resp.status().is_success() {
            return Err(StorageError::Io(std::io::Error::other(format!(
                "WebDAV PROPFIND returned HTTP {}",
                resp.status()
            ))));
        }
        let body = resp.text().await.map_err(|e| {
            StorageError::Io(std::io::Error::other(format!("WebDAV PROPFIND body: {e}")))
        })?;
        let base_path = reqwest::Url::parse(&url)
            .map_err(|e| StorageError::Config(format!("invalid WEBDAV_URL: {e}")))?
            .path()
            .trim_end_matches('/')
            .to_string();
        parse_multistatus(&body, &self.base_url, &base_path)
    }

    async fn delete(&self, id: &str) -> Result<(), StorageError> {
        let resp = self
            .client
            .delete(self.build_url(id))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await
            .map_err(|e| {
                StorageError::Io(std::io::Error::other(format!("WebDAV DELETE failed: {e}")))
            })?;
        // A missing object is already the desired state (idempotent delete).
        if resp.status().is_success() || resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }
        Err(StorageError::Io(std::io::Error::other(format!(
            "WebDAV DELETE returned HTTP {}",
            resp.status()
        ))))
    }

    async fn cleanup_expired(&self) -> Result<u64, StorageError> {
        let cutoff = SystemTime::now()
            .checked_sub(self.retention)
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let mut removed = 0u64;
        for info in self.list().await? {
            // Objects not created by this backend (no timestamp prefix) are
            // never deleted.
            if timestamp_from_key(&info.id).is_some_and(|ts| ts < cutoff) {
                self.delete(&info.id).await?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Parse a WebDAV `multistatus` PROPFIND response into stored-segment info.
///
/// Keeps only entries under `base_path` that are not collections; the
/// timestamp comes from our `{millis}_{seq}.m4v` key convention.
fn parse_multistatus(
    body: &str,
    base_url: &str,
    base_path: &str,
) -> Result<Vec<StoredSegmentInfo>, StorageError> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(body);
    let mut out = Vec::new();
    let base_prefix = format!("{}/", base_path.trim_end_matches('/'));
    let mut in_response = false;
    let mut href: Option<String> = None;
    let mut len: u64 = 0;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"response" => {
                    in_response = true;
                    href = None;
                    len = 0;
                }
                b"href" if in_response => {
                    href = Some(
                        reader
                            .read_text(e.name())
                            .map_err(|err| {
                                StorageError::Io(std::io::Error::other(format!(
                                    "WebDAV href: {err}"
                                )))
                            })?
                            .decode()
                            .map_err(|err| {
                                StorageError::Io(std::io::Error::other(format!(
                                    "WebDAV href encoding: {err}"
                                )))
                            })?
                            .trim()
                            .to_string(),
                    );
                }
                b"getcontentlength" if in_response => {
                    len = reader
                        .read_text(e.name())
                        .ok()
                        .and_then(|v| v.decode().ok())
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                }
                _ => {}
            },
            Ok(Event::End(e)) if e.local_name().as_ref() == b"response" => {
                in_response = false;
                if let Some(h) = href.take() {
                    // Skip the collection itself and anything outside our base.
                    let rel = h
                        .strip_prefix(&base_prefix)
                        .or_else(|| h.strip_prefix(base_path).map(|s| s.trim_start_matches('/')));
                    if let Some(id) = rel.filter(|id| !id.is_empty() && !id.ends_with('/')) {
                        out.push(StoredSegmentInfo {
                            id: id.to_string(),
                            path: format!("{}/{}", base_url.trim_end_matches('/'), id),
                            size_bytes: len,
                            timestamp: timestamp_from_key(id).unwrap_or(SystemTime::UNIX_EPOCH),
                        });
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(StorageError::Io(std::io::Error::other(format!(
                    "WebDAV PROPFIND XML: {e}"
                ))));
            }
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{basic_auth, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn make_segment(data: &[u8], start: SystemTime, seq: u64) -> Segment {
        Segment {
            data: data.to_vec(),
            start_time: start,
            duration_secs: 10,
            is_complete: true,
            sequence_num: seq,
        }
    }

    #[tokio::test]
    async fn from_env_success() {
        temp_env::with_vars(
            [
                ("WEBDAV_URL", Some("http://localhost:9999/dav/")),
                ("WEBDAV_USERNAME", Some("user")),
                ("WEBDAV_PASSWORD", Some("pass")),
            ],
            || {
                let store = WebdavStorage::from_env();
                assert!(store.is_ok());
            },
        );
    }

    #[tokio::test]
    async fn from_env_missing_url() {
        temp_env::with_vars(
            [
                ("WEBDAV_URL", None::<&str>),
                ("WEBDAV_USERNAME", Some("user")),
                ("WEBDAV_PASSWORD", Some("pass")),
            ],
            || {
                let err = WebdavStorage::from_env().unwrap_err();
                assert!(matches!(err, StorageError::Config(_)));
            },
        );
    }

    #[tokio::test]
    async fn from_env_invalid_url() {
        temp_env::with_vars(
            [
                ("WEBDAV_URL", Some("not a url")),
                ("WEBDAV_USERNAME", Some("user")),
                ("WEBDAV_PASSWORD", Some("pass")),
            ],
            || {
                let err = WebdavStorage::from_env().unwrap_err();
                assert!(matches!(err, StorageError::Config(_)));
            },
        );
    }

    #[tokio::test]
    async fn save_success() {
        let mock_server = MockServer::start().await;

        Mock::given(method("PUT"))
            .and(path("/dav/12345000_00000.m4v"))
            .and(basic_auth("user", "pass"))
            .respond_with(ResponseTemplate::new(201))
            .mount(&mock_server)
            .await;

        let store = WebdavStorage {
            client: Client::new(),
            base_url: format!("{}/dav", mock_server.uri()),
            username: "user".into(),
            password: "pass".into(),
            retention: Duration::from_secs(7 * 24 * 3600),
        };

        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(12345);
        let seg = make_segment(b"webdav data", start, 0);
        let saved = store.save(&seg).await.unwrap();

        assert!(saved.id.ends_with(".m4v"));
        assert_eq!(saved.size_bytes, 11);
    }

    #[tokio::test]
    async fn save_retry_then_success() {
        let mock_server = MockServer::start().await;

        // First respond with 503, then 201. `up_to_n_times` makes the 503
        // mock stop matching after its single hit (expect() only verifies,
        // it does not limit matching).
        Mock::given(method("PUT"))
            .and(path("/dav/12345000_00001.m4v"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(1)
            .expect(1)
            .mount(&mock_server)
            .await;

        Mock::given(method("PUT"))
            .and(path("/dav/12345000_00001.m4v"))
            .respond_with(ResponseTemplate::new(201))
            .expect(1)
            .mount(&mock_server)
            .await;

        let store = WebdavStorage {
            client: Client::new(),
            base_url: format!("{}/dav", mock_server.uri()),
            username: "user".into(),
            password: "pass".into(),
            retention: Duration::from_secs(7 * 24 * 3600),
        };

        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(12345);
        let seg = make_segment(b"retry data", start, 1);
        let saved = store.save(&seg).await.unwrap();

        assert!(saved.id.ends_with(".m4v"));
        assert_eq!(saved.size_bytes, 10);
    }

    #[tokio::test]
    async fn save_failure_after_retries() {
        let mock_server = MockServer::start().await;

        // Always return 500
        Mock::given(method("PUT"))
            .and(path("/dav/12345000_00002.m4v"))
            .respond_with(ResponseTemplate::new(500))
            .expect(3) // MAX_RETRIES
            .mount(&mock_server)
            .await;

        let store = WebdavStorage {
            client: Client::new(),
            base_url: format!("{}/dav", mock_server.uri()),
            username: "user".into(),
            password: "pass".into(),
            retention: Duration::from_secs(7 * 24 * 3600),
        };

        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(12345);
        let seg = make_segment(b"fail data", start, 2);
        let result = store.save(&seg).await;

        assert!(result.is_err());
    }

    fn multistatus(entries: &[(&str, u64)]) -> String {
        let mut s = String::from(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
             <D:multistatus xmlns:D=\"DAV:\">\
             <D:response><D:href>/dav/</D:href><D:propstat><D:prop>\
             <D:resourcetype><D:collection/></D:resourcetype>\
             </D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
        );
        for (name, size) in entries {
            s.push_str(&format!(
                "<D:response><D:href>/dav/{name}</D:href><D:propstat><D:prop>\
                 <D:getcontentlength>{size}</D:getcontentlength>\
                 </D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
            ));
        }
        s.push_str("</D:multistatus>");
        s
    }

    fn store(endpoint: &str) -> WebdavStorage {
        WebdavStorage {
            client: Client::new(),
            base_url: format!("{endpoint}/dav"),
            username: "user".into(),
            password: "pass".into(),
            retention: Duration::from_secs(7 * 24 * 3600),
        }
    }

    fn now_millis() -> u128 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    }

    #[tokio::test]
    async fn list_parses_propfind() {
        let mock = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .and(path("/dav/"))
            .and(basic_auth("user", "pass"))
            .respond_with(ResponseTemplate::new(207).set_body_string(multistatus(&[
                ("1000000_00000.m4v", 15),
                (&format!("{}_00001.m4v", now_millis()), 42),
            ])))
            .mount(&mock)
            .await;

        let infos = store(&mock.uri()).list().await.unwrap();
        assert_eq!(infos.len(), 2);
        let old = infos.iter().find(|i| i.id == "1000000_00000.m4v").unwrap();
        assert_eq!(old.size_bytes, 15);
        assert_eq!(
            old.timestamp,
            SystemTime::UNIX_EPOCH + Duration::from_millis(1_000_000)
        );
    }

    #[tokio::test]
    async fn delete_issues_a_delete() {
        let mock = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/dav/1000000_00000.m4v"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&mock)
            .await;
        store(&mock.uri())
            .delete("1000000_00000.m4v")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn cleanup_deletes_only_old_objects_it_created() {
        let mock = MockServer::start().await;
        let new = format!("{}_00001.m4v", now_millis());
        Mock::given(method("PROPFIND"))
            .and(path("/dav/"))
            .respond_with(ResponseTemplate::new(207).set_body_string(multistatus(&[
                ("1000000_00000.m4v", 15),
                (&new, 42),
                ("foreign-notes.txt", 3),
            ])))
            .mount(&mock)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/dav/1000000_00000.m4v"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&mock)
            .await;

        let removed = store(&mock.uri()).cleanup_expired().await.unwrap();
        assert_eq!(removed, 1);
    }
}
