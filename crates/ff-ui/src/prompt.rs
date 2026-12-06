use anyhow::{Result, bail};
use egui::{
    Context, Event, Id, Key, Modifiers, OutputCommand, TextEdit, Ui,
    text::{CCursor, CCursorRange},
};
use ff_core::Command;
use ff_engine::Request;

use crate::keys;

#[derive(Debug, Default)]
pub(crate) struct Prompt {
    pub(crate) active: bool,
    line: String,
    history: Vec<String>,
    position: Option<usize>,
    draft: String,
    move_cursor: bool,
    select_from: Option<usize>,
    // The shipped egui-winit has no OS clipboard backend. Cache the text it
    // would keep in-process so paste need not round-trip through the viewport.
    clipboard: String,
}

impl Prompt {
    pub(crate) fn open(&mut self, prefix: &str, value: Option<&str>) {
        self.line = if prefix.is_empty() {
            String::new()
        } else {
            format!("{prefix} ")
        };
        self.select_from = value.map(|value| {
            let start = self.line.chars().count();
            self.line.push_str(value);
            start
        });
        self.position = None;
        self.move_cursor = true;
        self.active = true;
    }

    pub(crate) fn draw(&mut self, ui: &mut Ui, width: f32) -> Option<&str> {
        self.clipboard_input(ui.ctx());
        let id = Id::unique("command-line");
        let enter = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowUp)) {
            if self.position.is_none() {
                self.draft.clone_from(&self.line);
            }
            if let Some(index) = self.position.unwrap_or(self.history.len()).checked_sub(1) {
                self.position = Some(index);
                self.line.clone_from(&self.history[index]);
                self.move_cursor = true;
            }
        } else if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowDown))
            && let Some(index) = self.position
        {
            self.position = self.history.get(index + 1).map(|_| index + 1);
            self.line
                .clone_from(self.position.map_or(&self.draft, |i| &self.history[i]));
            self.move_cursor = true;
        }
        if self.move_cursor {
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let end = CCursor::new(self.line.chars().count());
            let range = self.select_from.take().map_or_else(
                || CCursorRange::one(end),
                |start| CCursorRange::two(CCursor::new(start), end),
            );
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), id);
            self.move_cursor = false;
        }
        ui.memory_mut(|memory| memory.request_focus(id));
        ui.add(
            TextEdit::singleline(&mut self.line)
                .id(id)
                .desired_width(width),
        );
        ui.ctx().output(|output| {
            if let Some(text) = output
                .commands
                .iter()
                .rev()
                .find_map(|command| match command {
                    OutputCommand::CopyText(text) => Some(text),
                    _ => None,
                })
            {
                self.clipboard = text.replace("\r\n", "\n");
            }
        });
        let command = self.line.trim();
        if !enter || command.is_empty() {
            return None;
        }
        if self.history.last().is_none_or(|line| line != command) {
            self.history.push(command.to_owned());
        }
        self.position = None;
        Some(command)
    }

    fn clipboard_input(&self, ctx: &Context) {
        ctx.input_mut(|input| {
            for event in &mut input.events {
                if keys::paste_key(event) {
                    *event = Event::Paste(self.clipboard.clone());
                } else if let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = *event
                {
                    *event = match key {
                        Key::Copy => Event::Copy,
                        Key::Cut => Event::Cut,
                        Key::C if modifiers.command_only() => Event::Copy,
                        Key::X if modifiers.command_only() => Event::Cut,
                        Key::Insert if cfg!(windows) && modifiers.ctrl => Event::Copy,
                        Key::Delete if cfg!(windows) && modifiers.shift => Event::Cut,
                        _ => continue,
                    };
                }
            }
        });
    }
}

pub(crate) fn parse(line: &str, parser: fn(&str) -> Result<Request>) -> Result<Request> {
    if let Some("-p" | "--project") = line.split_whitespace().next() {
        bail!("-p is not available in the window prompt");
    }
    if line == "launcher" {
        bail!("launcher is not available in the window prompt");
    }
    let request = parser(line)?;
    if let Request::Command(
        command @ (Command::Serve { .. }
        | Command::Batch
        | Command::LauncherInstall
        | Command::LauncherRemove),
    ) = &request
    {
        bail!(
            "{} is not available in the window prompt",
            command.spec().name
        );
    }
    Ok(request)
}
