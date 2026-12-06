use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

use cpal::{DeviceId, HostId};
use ff_core::Command;
use serde_json::json;

use super::{InputFailure, Inventory, OpenedInput, PinnedInput};
use crate::Session;

const MIC: &str = "pipewire:review.source";

#[derive(Default)]
struct Script {
    duplicate: AtomicBool,
    builds: AtomicUsize,
}

struct ScriptedInventory(Arc<Script>);

impl Inventory for ScriptedInventory {
    type Device = &'static str;

    fn hosts(&self) -> Vec<HostId> {
        vec![HostId::PipeWire]
    }

    fn devices(
        &self,
        host: HostId,
    ) -> Result<impl Iterator<Item = (DeviceId, Self::Device)>, InputFailure> {
        if host != HostId::PipeWire {
            return Err(InputFailure::Inventory);
        }
        let id = DeviceId::new(host, "review.source");
        let duplicate = self.0.duplicate.load(Relaxed);
        Ok([
            Some((id.clone(), "First")),
            duplicate.then_some((id, "Second")),
        ]
        .into_iter()
        .flatten())
    }

    fn name(&self, device: &Self::Device) -> Option<String> {
        Some((*device).into())
    }

    fn open(&mut self, _: Self::Device) -> Result<OpenedInput, InputFailure> {
        self.0.builds.fetch_add(1, Relaxed);
        Err(InputFailure::Build)
    }
}

#[test]
fn selection_rejects_an_id_that_became_ambiguous_without_building_a_stream() {
    let script = Arc::new(Script::default());
    let backend = PinnedInput(ScriptedInventory(Arc::clone(&script)));
    let session = Session::start_with_input(None, false, backend).unwrap();
    assert_eq!(
        session.execute(Command::InputList.into()).result.unwrap(),
        json!([{"id": MIC, "name": "First"}])
    );

    script.duplicate.store(true, Relaxed);
    let reply = session.execute(
        Command::InputSelect {
            device_id: MIC.into(),
        }
        .into(),
    );
    assert_eq!(script.builds.load(Relaxed), 0);
    assert_eq!(reply.result.unwrap_err().code, "input_ambiguous");
}
