pub mod detector;

use detector::MotionEvent;

/// Build the SSE `alarm` payload for a motion event.
///
/// Motion rides the existing alarm channel (already advertised by every
/// device) instead of a new event name that would need a SPEC entry and a
/// frontend change in all three implementations. `source` lets clients tell
/// it apart from AI detections.
pub fn alarm_event(camera_id: &str, ev: &MotionEvent, timestamp_ms: u64) -> serde_json::Value {
    serde_json::json!({
        "camera_id": camera_id,
        "active": true,
        "source": "motion",
        "targets": 1,
        "bbox": {"x": ev.bbox.0, "y": ev.bbox.1, "w": ev.bbox.2, "h": ev.bbox.3},
        "score": ev.score,
        "timestamp": timestamp_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn alarm_event_carries_motion_source_bbox_and_score() {
        let ev = MotionEvent {
            bbox: (1, 2, 3, 4),
            score: 0.25,
            timestamp: Instant::now(),
        };
        let v = alarm_event("0", &ev, 1234);
        assert_eq!(v["camera_id"], "0");
        assert_eq!(v["active"], true);
        assert_eq!(v["source"], "motion");
        assert_eq!(v["targets"], 1);
        assert_eq!(v["bbox"]["x"], 1);
        assert_eq!(v["bbox"]["y"], 2);
        assert_eq!(v["bbox"]["w"], 3);
        assert_eq!(v["bbox"]["h"], 4);
        assert_eq!(v["score"], 0.25);
        assert_eq!(v["timestamp"], 1234);
    }
}
