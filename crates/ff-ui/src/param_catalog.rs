//! The timeline search combines native targets with CLAP metadata queried on demand.

use std::collections::BTreeMap;

use anyhow::Result;
use egui::{Button, Context, Id, Key, Modal, Modifiers, ScrollArea, TextStyle};
use ff_core::{
    AutomationScale, AutomationTarget, Command, InsertEffect, Project, Track, split_param_target,
};
use ff_engine::SessionHandle;
use serde_json::Value;

use crate::{plugin_catalog::Plugin, prompt::Prompt};

#[derive(Debug, Default)]
pub(crate) struct ParamCatalog {
    generation: u64,
    targets: BTreeMap<String, Listing>,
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
    target: AutomationTarget,
}

impl Param {
    fn from_row(id: u32, row: &Value) -> Option<Self> {
        Some(Self {
            id,
            label: label(row["module"].as_str()?, row["name"].as_str()?),
            target: AutomationTarget {
                unit: "",
                scale: AutomationScale::Linear,
                min: row["min"].as_f64()?,
                max: row["max"].as_f64()?,
                base: row["default"].as_f64()?,
                stepped: row["stepped"].as_bool()?,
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

pub(crate) fn insert_label(name: &str, parameter: &str) -> String {
    format!("{name} · {parameter}")
}

pub(crate) fn sources(track: &Track) -> impl Iterator<Item = (&str, &str)> {
    track
        .clap_id()
        .map(|plugin| (track.id(), plugin))
        .into_iter()
        .chain(track.inserts().iter().filter_map(|insert| {
            let InsertEffect::Clap(sound) = insert.effect() else {
                return None;
            };
            Some((insert.id(), sound.clap_id()))
        }))
}

impl ParamCatalog {
    pub(crate) fn sync(&mut self, project: &Project, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.targets.clear();
        }
        self.targets.retain(|id, listing| {
            project.clap_target(id).map(ff_core::ClapSound::clap_id)
                == Some(listing.plugin.as_str())
        });
    }

    pub(crate) fn open(
        &mut self,
        handle: &SessionHandle,
        project: &Project,
        track: &Track,
        effects: &[Plugin],
    ) -> Result<ParamSearch> {
        let mut rows = Vec::new();
        let plugins: Vec<_> = sources(track)
            .map(|(id, plugin)| (id.to_owned(), plugin.to_owned()))
            .collect();
        if plugins
            .iter()
            .any(|(id, plugin)| self.listing(id, plugin).is_none())
        {
            self.load(handle, track.id(), &plugins)?;
        }
        for (id, plugin) in &plugins {
            let insert = (id != track.id()).then_some(id.as_str());
            let name = insert.and_then(|_| Plugin::name_for(effects, plugin));
            if let Some(listing) = self.listing(id, plugin) {
                rows.extend(listing.params.iter().map(|param| {
                    let key = insert.map_or_else(
                        || format!("param:{}", param.id),
                        |id| format!("{id}.param:{}", param.id),
                    );
                    let label = name.or(insert).map_or_else(
                        || param.label.clone(),
                        |name| insert_label(name, &param.label),
                    );
                    SearchRow::new(key, label)
                }));
            }
        }
        rows.extend(project.automation_targets(track).filter_map(|(key, _)| {
            split_param_target(&key)
                .is_none()
                .then(|| SearchRow::new(key.clone(), key))
        }));
        let mut prompt = Prompt::default();
        prompt.open("", None, None);
        Ok(ParamSearch {
            track: track.id().to_owned(),
            plugins,
            rows,
            generation: self.generation,
            prompt,
            row: 0,
        })
    }

    fn load(
        &mut self,
        handle: &SessionHandle,
        track: &str,
        plugins: &[(String, String)],
    ) -> Result<()> {
        let list = handle
            .execute_in_generation(
                Command::AutomationTargets {
                    track: track.to_owned(),
                    all: true,
                }
                .into(),
                self.generation,
            )
            .result?;
        let targets = list["targets"].as_array().into_iter().flatten();
        for (id, plugin) in plugins {
            let params = targets
                .clone()
                .filter_map(|row| {
                    let (insert, param) = split_param_target(row["target"].as_str()?)?;
                    (insert.unwrap_or(track) == id
                        && row["plugin"] == *plugin
                        && row["reason"].is_null())
                    .then_some(())?;
                    Param::from_row(param.parse().ok()?, row)
                })
                .collect();
            self.targets.insert(
                id.clone(),
                Listing {
                    plugin: plugin.clone(),
                    params,
                },
            );
        }
        Ok(())
    }

    fn listing(&self, id: &str, plugin: &str) -> Option<&Listing> {
        self.targets
            .get(id)
            .filter(|listing| listing.plugin == plugin)
    }

    pub(crate) fn target(&self, track: &Track, key: &str) -> Option<(AutomationTarget, &str)> {
        let (insert, selector) = split_param_target(key)?;
        let id: u32 = selector.parse().ok()?;
        let (target, plugin) = match insert {
            Some(insert) => (insert, track.clap_insert(insert)?.clap_id()),
            None => (track.id(), track.clap_id()?),
        };
        let param = self
            .listing(target, plugin)?
            .params
            .iter()
            .find(|param| param.id == id)?;
        Some((param.target, &param.label))
    }
}

#[derive(Debug)]
struct SearchRow {
    key: String,
    label: String,
    search: String,
}

impl SearchRow {
    fn new(key: String, label: String) -> Self {
        Self {
            key,
            search: label.to_lowercase(),
            label,
        }
    }
}

#[derive(Debug)]
pub(crate) struct ParamSearch {
    pub(crate) track: String,
    plugins: Vec<(String, String)>,
    rows: Vec<SearchRow>,
    generation: u64,
    prompt: Prompt,
    row: usize,
}

pub(crate) enum Choice {
    Select(String),
    Close,
}

impl ParamSearch {
    pub(crate) fn draw(
        &mut self,
        ctx: &Context,
        project: &Project,
        generation: u64,
        clipboard: &Prompt,
    ) -> Option<Choice> {
        if self.generation != generation
            || !project.track(&self.track).is_ok_and(|track| {
                sources(track).eq(self
                    .plugins
                    .iter()
                    .map(|(id, plugin)| (id.as_str(), plugin.as_str())))
            })
        {
            return Some(Choice::Close);
        }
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
            let heading = ui.label("Search automation controls");
            let query = self.prompt.search(ui, width, heading.id).to_lowercase();
            let matches: Vec<_> = self
                .rows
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
                            return Some(*param);
                        }
                        if !(up || down) && button.gained_focus() {
                            self.row = index;
                        }
                    }
                    None
                })
                .inner;
            chosen.or_else(|| enter.then(|| matches.get(self.row).copied()).flatten())
        });
        if modal.should_close() {
            Some(Choice::Close)
        } else {
            modal.inner.map(|param| Choice::Select(param.key.clone()))
        }
    }
}
