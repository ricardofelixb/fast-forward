use std::{cell::OnceCell, rc::Rc};

use ff_core::Command;
use ff_engine::SessionHandle;

#[derive(Debug)]
pub(crate) struct Plugin {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) vendor: String,
}

#[derive(Debug, Default)]
pub(crate) struct PluginCatalog(OnceCell<Rc<[Plugin]>>);

impl PluginCatalog {
    pub(crate) fn get(&self, handle: &SessionHandle) -> &Rc<[Plugin]> {
        // Discovery is fixed for the life of this session, including across project opens.
        self.0.get_or_init(|| {
            let command = Command::PluginList {
                kind: Some("instrument".into()),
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
        })
    }
}
