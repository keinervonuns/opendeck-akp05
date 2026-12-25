use std::{collections::VecDeque, sync::Mutex, time::Duration};

use openaction::global_events::SetImageEvent;
use tokio::sync::Notify;

/// Minimum pause between image writes. Without it, turning a dial that redraws its
/// tile on every step can hang the CN003 firmware until it is unplugged.
pub const IMAGE_INTERVAL: Duration = Duration::from_millis(50);

/// Images waiting to be written, keeping only the newest one for each tile.
#[derive(Default)]
pub struct ImageQueue {
    pending: Mutex<VecDeque<SetImageEvent>>,
    added: Notify,
}

impl ImageQueue {
    pub fn push(&self, event: SetImageEvent) {
        let mut pending = self.pending.lock().unwrap();
        if event.position.is_none() {
            // Clearing the whole device replaces everything queued before it
            pending.clear();
            pending.push_back(event);
        } else if let Some(queued) = pending
            .iter_mut()
            .find(|e| e.position == event.position && e.controller == event.controller)
        {
            // Keep its place in the queue, so a busy tile can't hold up the others
            *queued = event;
        } else {
            pending.push_back(event);
        }
        drop(pending);
        self.added.notify_one();
    }

    pub async fn next(&self) -> SetImageEvent {
        loop {
            let event = self.pending.lock().unwrap().pop_front();
            if let Some(event) = event {
                return event;
            }
            self.added.notified().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(controller: &str, position: Option<u8>, image: &str) -> SetImageEvent {
        serde_json::from_value(serde_json::json!({
            "device": "n4-test",
            "controller": controller,
            "position": position,
            "image": image,
        }))
        .unwrap()
    }

    async fn drain(queue: &ImageQueue) -> Vec<String> {
        let mut images = Vec::new();
        while !queue.pending.lock().unwrap().is_empty() {
            images.push(queue.next().await.image.unwrap());
        }
        images
    }

    #[tokio::test]
    async fn keeps_only_the_newest_image_for_each_tile() {
        let queue = ImageQueue::default();
        queue.push(event("Encoder", Some(0), "dial old"));
        queue.push(event("Keypad", Some(0), "key"));
        queue.push(event("Encoder", Some(0), "dial new"));
        assert_eq!(drain(&queue).await, ["dial new", "key"]);
    }

    #[tokio::test]
    async fn clearing_the_device_drops_earlier_images_only() {
        let queue = ImageQueue::default();
        queue.push(event("Keypad", Some(1), "before"));
        queue.push(event("Keypad", None, "clear"));
        queue.push(event("Keypad", Some(1), "after"));
        assert_eq!(drain(&queue).await, ["clear", "after"]);
    }
}
