use serde::Serialize;
use std::sync::Arc;
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct EventBus {
    sender: Arc<broadcast::Sender<HostEvent>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct HostEvent {
    pub name: String,
    pub payload: serde_json::Value,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity.max(16));
        Self {
            sender: Arc::new(sender),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<HostEvent> {
        self.sender.subscribe()
    }

    pub fn emit<T: Serialize>(&self, name: &str, payload: T) {
        let payload = serde_json::to_value(payload)
            .unwrap_or_else(|_| serde_json::json!({"error":"serialization failed"}));
        let _ = self.sender.send(HostEvent {
            name: name.to_owned(),
            payload,
        });
    }

    pub fn runtime_state(&self, payload: impl Serialize) {
        self.emit("runtime:state", payload);
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(128)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn emits_serializable_events() {
        let events = EventBus::default();
        let mut receiver = events.subscribe();
        events.emit("chat:event", serde_json::json!({"text":"hello"}));
        let event = receiver.recv().await.unwrap();
        assert_eq!(event.name, "chat:event");
        assert_eq!(event.payload["text"], "hello");
    }
}
