use ff_core::Project;
use ff_engine::live::{EngineInput, LiveEngine};

pub(super) fn new(project: &Project, rate: u32) -> (LiveEngine, EngineInput) {
    LiveEngine::new(project, rate, Default::default())
}
