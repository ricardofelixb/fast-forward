use std::{cell::OnceCell, rc::Rc};

use ff_core::Command;
use ff_engine::SessionHandle;

#[derive(Debug)]
pub(crate) struct Plugin {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) vendor: String,
}

impl Plugin {
    pub(crate) fn name_for<'a>(plugins: &'a [Self], id: &str) -> Option<&'a str> {
        plugins
            .iter()
            .find(|plugin| plugin.id == id)
            .map(|plugin| plugin.name.as_str())
    }
}

#[derive(Debug, Default)]
pub(crate) struct PluginCatalog {
    instruments: OnceCell<Rc<[Plugin]>>,
    effects: OnceCell<Rc<[Plugin]>>,
}

impl PluginCatalog {
    pub(crate) fn instruments(&self, handle: &SessionHandle) -> &Rc<[Plugin]> {
        self.instruments.get_or_init(|| list(handle, "instrument"))
    }

    pub(crate) fn effects(&self, handle: &SessionHandle) -> &[Plugin] {
        self.effects.get_or_init(|| list(handle, "effect"))
    }
}

fn list(handle: &SessionHandle, kind: &str) -> Rc<[Plugin]> {
    // Discovery is fixed for the life of this session, including across project opens.
    let command = Command::PluginList {
        kind: Some(kind.into()),
    };
    let Ok(list) = handle.execute(command.into()).result else {
        return Rc::from([]);
    };
    list["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(Plugin {
                id: entry["id"].as_str()?.into(),
                name: entry["name"].as_str()?.into(),
                vendor: entry["vendor"].as_str()?.into(),
            })
        })
        .collect()
}
