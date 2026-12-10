//! Parameter metadata is queried only when opening the timeline search.

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use egui::{Button, Context, Id, Key, Modal, Modifiers, ScrollArea, TextStyle};
use ff_core::{AutomationScale, AutomationTarget, Command, Project, Track};
use ff_engine::SessionHandle;
use serde_json::Value;

use crate::prompt::Prompt;

#[derive(Debug, Default)]
pub(crate) struct ParamCatalog {
    generation: u64,
    tracks: BTreeMap<String, Listing>,
}

#[derive(Debug)]
struct Listing {
    plugin: String,
    params: Vec<Param>,
}

#[derive(Debug)]
struct Param {
    id: u32,
    label: String,
    search: String,
    target: AutomationTarget,
}

impl Param {
    fn from_row(row: &Value) -> Option<Self> {
        let label = label(row["module"].as_str()?, row["name"].as_str()?);
        Some(Self {
            id: u32::try_from(row["id"].as_u64()?).ok()?,
            search: label.to_lowercase(),
            label,
            target: AutomationTarget {
                unit: "",
                scale: AutomationScale::Linear,
                min: row["min"].as_f64()?,
                max: row["max"].as_f64()?,
                base: row["default"].as_f64()?,
                stepped: row["flags"]
                    .as_array()?
                    .iter()
                    .any(|flag| flag == "stepped"),
            },
        })
    }
}

pub(crate) fn label(module: &str, name: &str) -> String {
    if module.is_empty() {
        name.to_owned()
    } else {
        format!("{module}/{name}")
    }
}

impl ParamCatalog {
    pub(crate) fn sync(&mut self, project: &Project, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.tracks.clear();
        }
        self.tracks.retain(|id, listing| {
            project.track(id).ok().and_then(Track::clap_id) == Some(listing.plugin.as_str())
        });
    }

    pub(crate) fn open(&mut self, handle: &SessionHandle, track: &Track) -> Result<ParamSearch> {
        let plugin = track
            .clap_id()
            .ok_or_else(|| anyhow::anyhow!("Arm a note track with a CLAP instrument first."))?;
        if self.listing(track).is_none() {
            let reply = handle.execute(
                Command::PluginParamList {
                    target: track.id().to_owned(),
                    find: None,
                    automatable: true,
                }
                .into(),
            );
            let list = reply.result?;
            ensure!(
                list["plugin"] == plugin,
                "The track's plugin changed. Try again."
            );
            let params = list["params"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Param::from_row)
                .collect();
            self.tracks.insert(
                track.id().to_owned(),
                Listing {
                    plugin: plugin.to_owned(),
                    params,
                },
            );
        }
        let mut prompt = Prompt::default();
        prompt.open("", None, None);
        Ok(ParamSearch {
            track: track.id().to_owned(),
            plugin: plugin.to_owned(),
            generation: self.generation,
            prompt,
            row: 0,
        })
    }

    fn listing(&self, track: &Track) -> Option<&Listing> {
        self.tracks
            .get(track.id())
            .filter(|listing| track.clap_id() == Some(listing.plugin.as_str()))
    }

    pub(crate) fn target(&self, track: &Track, key: &str) -> Option<(AutomationTarget, &str)> {
        let id: u32 = key.strip_prefix("param:")?.parse().ok()?;
        let param = self
            .listing(track)?
            .params
            .iter()
            .find(|param| param.id == id)?;
        Some((param.target, &param.label))
    }
}

#[derive(Debug)]
pub(crate) struct ParamSearch {
    pub(crate) track: String,
    plugin: String,
    generation: u64,
    prompt: Prompt,
    row: usize,
}

pub(crate) enum Choice {
    Select(u32),
    Close,
}

impl ParamSearch {
    pub(crate) fn draw(
        &mut self,
        ctx: &Context,
        catalog: &ParamCatalog,
        clipboard: &Prompt,
    ) -> Option<Choice> {
        let Some(listing) = catalog.tracks.get(&self.track).filter(|listing| {
            self.generation == catalog.generation && self.plugin == listing.plugin
        }) else {
            return Some(Choice::Close);
        };
        clipboard.paste_input(ctx);
        let modal = Modal::new(Id::unique("automation-parameters")).show(ctx, |ui| {
            let (up, down, enter) = ui.input_mut(|input| {
                (
                    input.consume_key(Modifiers::NONE, Key::ArrowUp),
                    input.consume_key(Modifiers::NONE, Key::ArrowDown),
                    input.consume_key(Modifiers::NONE, Key::Enter),
                )
            });
            let font = TextStyle::Monospace.resolve(ui.style());
            let width = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M')) * 40.0;
            let heading = ui.label("Search plugin parameters");
            let query = self.prompt.search(ui, width, heading.id).to_lowercase();
            let matches: Vec<_> = listing
                .params
                .iter()
                .filter(|param| {
                    query
                        .split_whitespace()
                        .all(|term| param.search.contains(term))
                })
                .collect();
            self.row = (self.row + usize::from(down))
                .saturating_sub(usize::from(up))
                .min(matches.len().saturating_sub(1));
            if matches.is_empty() {
                ui.label("No matching parameters");
            }
            let chosen = ScrollArea::vertical()
                .max_height(width * 0.6)
                .show(ui, |ui| {
                    for (index, param) in matches.iter().enumerate() {
                        let button = ui.add(Button::selectable(self.row == index, &param.label));
                        if self.row == index && (up || down) {
                            button.scroll_to_me(None);
                        }
                        if button.clicked() {
                            return Some(param.id);
                        }
                        if !(up || down) && button.gained_focus() {
                            self.row = index;
                        }
                    }
                    None
                })
                .inner;
            chosen.or_else(|| {
                enter
                    .then(|| matches.get(self.row).map(|param| param.id))
                    .flatten()
            })
        });
        if modal.should_close() {
            Some(Choice::Close)
        } else {
            modal.inner.map(Choice::Select)
        }
    }
}
