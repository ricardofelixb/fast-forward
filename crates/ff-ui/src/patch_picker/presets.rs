use std::{collections::BTreeMap, rc::Rc};

use ff_core::{Command, Track};
use ff_engine::SessionHandle;
use serde_json::Value;

#[derive(Debug)]
pub(super) struct Preset {
    pub(super) reference: String,
    pub(super) name: String,
    pub(super) category: String,
    pub(super) collection: String,
    from_folder: bool,
    search_fields: Vec<String>,
}

impl Preset {
    fn from_reply(row: &Value) -> Option<Self> {
        let name = row["name"].as_str()?;
        let category = row["category"].as_str()?;
        let collection = row["collection"].as_str()?;
        let features = row["features"].as_array().into_iter().flatten();
        Some(Self {
            reference: row["ref"].as_str()?.into(),
            name: name.into(),
            category: category.into(),
            collection: collection.into(),
            from_folder: row["source"] == "folder",
            search_fields: [name, category, collection]
                .into_iter()
                .chain(features.filter_map(Value::as_str))
                .map(str::to_lowercase)
                .collect(),
        })
    }

    /// Marks presets that came from a registered folder rather than discovery.
    pub(super) fn marker(&self) -> &'static str {
        if self.from_folder { "  Folder" } else { "" }
    }

    pub(super) fn details(&self) -> String {
        format!("{}  {}{}", self.category, self.collection, self.marker())
    }

    pub(super) fn matches(&self, query: &str) -> bool {
        query
            .split_whitespace()
            .all(|term| self.search_fields.iter().any(|field| field.contains(term)))
    }
}

#[derive(Clone, Debug)]
pub(super) enum Presets {
    Hidden,
    Pending,
    Ready(Rc<[Preset]>),
}

/// One picker owns this catalog for its fixed track. A missing plugin entry is pending
/// or not yet requested; only final results are cached, including empty lists.
#[derive(Debug, Default)]
pub(super) struct Catalog(BTreeMap<String, Presets>);

impl Catalog {
    pub(super) fn get(&self, track: &Track) -> Presets {
        track.clap_id().map_or(Presets::Hidden, |id| {
            self.0.get(id).cloned().unwrap_or(Presets::Pending)
        })
    }

    pub(super) fn poll(&mut self, track: &Track, handle: &SessionHandle) {
        let Some(id) = track.clap_id().filter(|id| !self.0.contains_key(*id)) else {
            return;
        };
        let command = Command::PluginPresetList {
            target: track.id().into(),
            find: None,
            no_wait: true,
        };
        let rows = match handle.execute(command.into()).result {
            Ok(reply) if reply["plugin"] == id && reply["complete"] == true => {
                let rows: Rc<[_]> = reply["presets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Preset::from_reply)
                    .collect();
                if reply["supported"] == false || rows.is_empty() {
                    Presets::Hidden
                } else {
                    Presets::Ready(rows)
                }
            }
            Ok(_) => return, // Pending, or the track changed between snapshots.
            Err(_) => {
                if handle
                    .snapshot()
                    .track(track.id())
                    .ok()
                    .and_then(Track::clap_id)
                    != Some(id)
                {
                    return;
                }
                Presets::Hidden
            }
        };
        self.0.insert(id.into(), rows);
    }
}
