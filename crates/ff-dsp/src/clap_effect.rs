use ff_clap::{BLOCK_FRAMES, BlockTime, OfflineEffect};
use ff_core::{ClapSound, CommandError};

use crate::effects::{QUIET, Stereo};

/// Adapts the frame mixer to CLAP blocks without depending on its caller's chunk size.
#[derive(Debug)]
pub(crate) struct ClapSlot {
    location: String,
    sound: ClapSound,
    effect: Option<OfflineEffect>,
    input: [Stereo; BLOCK_FRAMES],
    output: [Stereo; BLOCK_FRAMES],
    audible_end: usize,
    ringing: bool,
    offset: usize,
    block_time: Option<BlockTime>,
}

impl ClapSlot {
    pub(crate) fn new(owner: &str, insert: &str, sound: &ClapSound) -> Self {
        Self {
            location: format!("{owner} insert {insert}"),
            sound: sound.clone(),
            effect: None,
            input: [[0.0; 2]; BLOCK_FRAMES],
            output: [[0.0; 2]; BLOCK_FRAMES],
            audible_end: 0,
            ringing: false,
            offset: 0,
            block_time: None,
        }
    }

    pub(crate) fn prepare_offline(&mut self, rate: u32) -> Result<(), CommandError> {
        self.effect = Some(
            ff_clap::prepare_effect(self.sound.clap_id(), rate, self.sound.state().cloned())
                .map_err(|error| self.error(error))?,
        );
        Ok(())
    }

    pub(crate) fn unprepared(&self) -> Option<CommandError> {
        self.effect
            .is_none()
            .then(|| self.error("offline effect was not prepared"))
    }

    pub(crate) fn process(
        &mut self,
        input: Stereo,
        time: BlockTime,
    ) -> Result<Stereo, CommandError> {
        let Some(effect) = &mut self.effect else {
            // Live chains do not yet activate effects. Offline reads reject unprepared slots.
            return Ok(input);
        };
        if self.offset == 0 {
            self.block_time = Some(time);
        }
        let output = self.output[self.offset];
        self.input[self.offset] = input;
        self.offset += 1;
        if self.offset == BLOCK_FRAMES {
            let time = self
                .block_time
                .expect("the first input frame set block time");
            self.ringing = match effect.process(&self.input, &[], time) {
                Ok(ringing) => ringing,
                Err(error) => return Err(self.error(error)),
            };
            self.output = std::array::from_fn(|offset| effect.sample(offset));
            self.audible_end = self
                .output
                .iter()
                .rposition(|frame| frame.iter().any(|sample| sample.abs() >= QUIET))
                .map_or(0, |last| last + 1);
            self.offset = 0;
        }
        Ok(output)
    }

    pub(crate) fn pending(&self) -> bool {
        // The plugin can stop ringing before the mixer has played its last block.
        self.ringing || self.offset < self.audible_end
    }

    fn error(&self, detail: impl std::fmt::Display) -> CommandError {
        CommandError::new(
            "clap_unavailable",
            format!(
                "{}: CLAP effect {:?}: {detail}",
                self.location,
                self.sound.clap_id()
            ),
            "Check that a compatible stereo effect with this descriptor ID is installed.",
        )
    }
}
