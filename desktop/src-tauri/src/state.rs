use crate::error::Result;
use crate::events::EventBus;
use crate::paths::AppPaths;
use crate::studio_api::{StudioApi, StudioService};
use crate::supervisor::Supervisor;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

pub struct AppState {
    pub paths: AppPaths,
    pub events: EventBus,
    pub supervisor: Supervisor,
    pub api: StudioApi,
    pub chats: Mutex<HashMap<String, (String, CancellationToken)>>,
    pub exiting: AtomicBool,
    pub mutations: Mutex<()>,
}

impl AppState {
    pub async fn new(paths: AppPaths) -> Result<Self> {
        paths.initialize()?;
        let events = EventBus::default();
        let supervisor = Supervisor::with_events(paths.clone(), events.clone())?;
        let api = StudioApi::new()?.with_paths(paths.clone());
        api.set_origin(StudioService::AstrBot, "http://127.0.0.1:6185")
            .await?;
        api.set_origin(StudioService::SnowLuma, "http://127.0.0.1:5099")
            .await?;
        Ok(Self {
            paths,
            events,
            supervisor,
            api,
            chats: Mutex::new(HashMap::new()),
            exiting: AtomicBool::new(false),
            mutations: Mutex::new(()),
        })
    }
}
