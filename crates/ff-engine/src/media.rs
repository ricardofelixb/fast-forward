//! Probe and decode audio files off the audio thread.

pub(crate) mod analysis;
mod bundle;
mod import;
mod lossless;
mod ogg;
pub(crate) mod probe;
mod rate;
mod tune;

pub(crate) use bundle::save_with_audio;
pub use import::prepare_for_project;
pub use rate::resample;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fmt::Display,
    fs::{self, File},
    io::{self, BufRead, BufReader},
    num::NonZeroUsize,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::SystemTime,
};

use ff_core::{
    CatalogEntry, CatalogId, CatalogOrigin, CatalogPayload, CommandError, Patch, Project, TrackKind,
};
use ff_dsp::{AudioPool, ClipTransform, Pcm};
use nanomp3::{DecodeError, Decoder, MAX_SAMPLES_PER_FRAME, VbrTag, for_each_frame_reader};
use serde::{Deserialize, Serialize};

const LIMIT_MINUTES: u64 = 20;

/// Native-rate mono extrema for drawing a waveform without the decoded samples.
#[derive(Debug)]
pub struct Peaks {
    /// Native sample rate in frames per second.
    pub rate: u32,
    /// Native frames per bucket.
    pub per: usize,
    /// Minimum and maximum of each bucket, scaled to -127 through 127.
    pub min_max: Box<[[i8; 2]]>,
}

/// Downmix to mono and collect the extrema of each group of 256 frames.
pub fn peaks(pcm: &Pcm) -> Peaks {
    const PER: usize = 256;
    #[expect(clippy::cast_possible_truncation, reason = "rounded peaks fit in i8")]
    let quantize = |sample: f32| (sample.clamp(-1.0, 1.0) * 127.0).round() as i8;
    let min_max = pcm
        .frames
        .chunks(PER)
        .map(|chunk| {
            let (min, max) = chunk.iter().fold(
                (f32::INFINITY, f32::NEG_INFINITY),
                |(min, max), &[left, right]| {
                    let mono = f32::midpoint(left, right);
                    (min.min(mono), max.max(mono))
                },
            );
            [quantize(min), quantize(max)]
        })
        .collect();
    Peaks {
        rate: pcm.rate,
        per: PER,
        min_max,
    }
}

// The optional catalog ID distinguishes sampler uses from audio clip IDs.
type MediaUse<'a> = (&'a str, Option<CatalogId<'a>>, &'a str);

fn audio_references(project: &Project, include_muted: bool) -> impl Iterator<Item = MediaUse<'_>> {
    let clips = project
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .filter(move |clip| include_muted || !clip.muted())
        .filter_map(|clip| Some((clip.audio()?.file(), None, clip.id())));
    clips.chain(sampler_references(project, project.catalog()))
}

fn sampler_references<'a>(
    project: &'a Project,
    entries: impl Iterator<Item = CatalogEntry<'a>>,
) -> impl Iterator<Item = MediaUse<'a>> {
    let mut factory_targets = BTreeSet::new();
    for entry in project
        .tracks()
        .iter()
        .filter(|track| track.kind() == TrackKind::Notes)
        .filter_map(|track| project.track_sound(track))
    {
        match entry.payload {
            CatalogPayload::Patch(_) if entry.id.origin == CatalogOrigin::Factory => {
                factory_targets.insert(entry.id);
            }
            CatalogPayload::Kit(kit) => {
                factory_targets.extend(
                    kit.pads()
                        .iter()
                        .filter_map(|pad| project.resolve_pad(entry.id.origin, pad).ok())
                        .map(|(_, id)| id)
                        .filter(|id| id.origin == CatalogOrigin::Factory),
                );
            }
            _ => {}
        }
    }
    entries
        .filter(move |entry| {
            // Unused project patches still own their media, including on Save As.
            entry.id.origin == CatalogOrigin::Project || factory_targets.contains(&entry.id)
        })
        .filter_map(|entry| Some((entry.id, entry.patch()?)))
        .flat_map(|(id, patch)| {
            patch_samples(patch)
                .filter(|(file, _)| !file.starts_with("factory:"))
                .map(move |(file, block)| (file, Some(id), block))
        })
}

fn patch_samples(patch: &Patch) -> impl Iterator<Item = (&str, &str)> {
    patch
        .blocks()
        .iter()
        .filter_map(|block| Some((block.sample()?, block.id())))
}

pub(crate) fn references(project: &Project) -> BTreeMap<&str, BTreeSet<String>> {
    used_by(project, audio_references(project, true))
}

fn used_by<'a>(
    project: &Project,
    uses: impl Iterator<Item = MediaUse<'a>>,
) -> BTreeMap<&'a str, BTreeSet<String>> {
    let mut files = BTreeMap::<_, BTreeSet<_>>::new();
    for (file, patch, id) in uses {
        let usage = patch.map_or_else(
            || id.to_owned(),
            |patch| format!("{}.{id}", project.sound_reference(patch)),
        );
        files.entry(file).or_default().insert(usage);
    }
    files
}

pub(crate) fn missing_audio(
    project: &Project,
    mut available: impl FnMut(&str) -> bool,
) -> BTreeMap<&str, BTreeSet<String>> {
    let mut files = references(project);
    files.retain(|file, _| !available(file));
    files
}

pub(crate) fn render_pool(
    project: &Project,
    directory: Option<&Path>,
    rate: u32,
    required_file: Option<&str>,
) -> Result<AudioPool, CommandError> {
    let mut cache = AudioCache::default();
    cache.set_project_directory(directory);
    let pool = cache.sync(project, rate);
    let uses = audio_references(project, required_file.is_some());
    let missing = used_by(
        project,
        uses.filter(|(file, _, _)| {
            required_file.is_none_or(|required| *file == required) && pool.get(file).is_none()
        }),
    );
    if missing.is_empty() {
        return Ok(pool);
    }
    let files = missing
        .into_iter()
        .map(|(file, ids)| {
            format!(
                "{file} ({})",
                ids.into_iter().collect::<Vec<_>>().join(", ")
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    Err(CommandError::new(
        "missing_audio",
        format!("missing audio: {files}."),
        "Put the files back or import them again; fast-forward audio list shows every file.",
    ))
}

fn file_metadata(path: &Path) -> Option<fs::Metadata> {
    fs::metadata(path).ok().filter(fs::Metadata::is_file)
}

pub(crate) fn decodable(path: &Path) -> bool {
    file_metadata(path).is_some() && decode(path).is_ok()
}

#[derive(Debug, Default)]
pub(crate) struct AudioCache {
    folder: Option<PathBuf>,
    entries: BTreeMap<String, CachedAudio>,
}

type FileStamp = (Option<SystemTime>, u64);

#[derive(Debug)]
struct CachedAudio {
    stamp: FileStamp,
    native: Option<Arc<Pcm>>,
    peaks: Option<Arc<Peaks>>,
    rates: BTreeMap<u32, Arc<Pcm>>,
    prepared: BTreeMap<(u32, ClipTransform), Arc<Pcm>>,
}

impl CachedAudio {
    fn decode(path: &Path, stamp: FileStamp) -> Self {
        let native = decode(path).ok();
        Self {
            stamp,
            peaks: native.as_ref().map(|pcm| Arc::new(peaks(pcm))),
            native: native.map(Arc::new),
            rates: BTreeMap::new(),
            prepared: BTreeMap::new(),
        }
    }

    fn pcm(&self, rate: u32) -> Option<&Arc<Pcm>> {
        self.native
            .as_ref()
            .filter(|pcm| pcm.rate == rate)
            .or_else(|| self.rates.get(&rate))
    }

    fn is_ready(
        &self,
        stamp: FileStamp,
        rate: u32,
        transforms: Option<&BTreeSet<ClipTransform>>,
    ) -> bool {
        if self.stamp != stamp {
            return false;
        }
        // Cache failed decodes until the file changes, too.
        self.native.is_none()
            || (self.pcm(rate).is_some()
                && transforms
                    .into_iter()
                    .flatten()
                    .all(|&transform| self.prepared.contains_key(&(rate, transform))))
    }

    fn prepare(
        &mut self,
        rate: u32,
        transforms: Option<&BTreeSet<ClipTransform>>,
    ) -> Option<&Arc<Pcm>> {
        let native = self.native.as_ref()?;
        let pcm = if native.rate == rate {
            native
        } else {
            self.rates
                .entry(rate)
                .or_insert_with(|| Arc::new(resample(native, rate)))
        };
        for &transform in transforms.into_iter().flatten() {
            self.prepared
                .entry((rate, transform))
                .or_insert_with(|| Arc::new(transform.prepare(pcm)));
        }
        Some(pcm)
    }
}

struct AudioLoad<'a> {
    file: &'a str,
    path: PathBuf,
    stamp: FileStamp,
    transforms: Option<&'a BTreeSet<ClipTransform>>,
    entry: Option<CachedAudio>,
}

fn complete_loads(loads: &mut [AudioLoad<'_>], rate: u32) {
    let load = |job: &mut AudioLoad<'_>| {
        job.entry
            .get_or_insert_with(|| CachedAudio::decode(&job.path, job.stamp))
            .prepare(rate, job.transforms);
    };
    if loads.len() <= 1 {
        loads.iter_mut().for_each(load);
        return;
    }
    let workers = thread::available_parallelism()
        .map_or(1, NonZeroUsize::get)
        .min(loads.len());
    if workers == 1 {
        loads.iter_mut().for_each(load);
        return;
    }
    // Workers only lock to take the next job. Their results stay in file order.
    let jobs = Mutex::new(loads.iter_mut());
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let next = jobs
                        .lock()
                        .expect("taking the next job does not panic")
                        .next();
                    let Some(job) = next else { break };
                    load(job);
                }
            });
        }
    });
}

impl AudioCache {
    pub(crate) fn waveforms(&self) -> BTreeMap<String, Arc<Peaks>> {
        self.entries
            .iter()
            .filter_map(|(file, entry)| Some((file.clone(), Arc::clone(entry.peaks.as_ref()?))))
            .collect()
    }

    pub(crate) fn set_project_path(&mut self, path: Option<&Path>) {
        self.set_project_directory(path.and_then(Path::parent));
    }

    fn set_project_directory(&mut self, folder: Option<&Path>) {
        if folder != self.folder.as_deref() {
            self.entries.clear();
            self.folder = folder.map(Path::to_owned);
        }
    }

    pub(crate) fn sync(&mut self, project: &Project, rate: u32) -> AudioPool {
        let mut pool = AudioPool::default();
        if self.folder.is_none() {
            return pool;
        }
        let mut transforms = BTreeMap::<_, BTreeSet<_>>::new();
        for audio in project
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .filter_map(|clip| clip.audio())
        {
            if let Some(transform) = ClipTransform::for_clip(audio, project.tempo()) {
                transforms
                    .entry(audio.file())
                    .or_default()
                    .insert(transform);
            }
        }
        let files: BTreeSet<_> = audio_references(project, true)
            .map(|(file, _, _)| file)
            .collect();
        self.entries.retain(|file, _| files.contains(file.as_str()));
        let mut loads = Vec::new();
        for file in files {
            let Some((path, stamp)) = self.locate(file) else {
                self.entries.remove(file);
                continue;
            };
            let transforms = transforms.get(file);
            if self
                .entries
                .get(file)
                .is_some_and(|entry| entry.is_ready(stamp, rate, transforms))
            {
                continue;
            }
            let entry = self
                .entries
                .remove(file)
                .filter(|entry| entry.stamp == stamp);
            loads.push(AudioLoad {
                file,
                path,
                stamp,
                transforms,
                entry,
            });
        }
        complete_loads(&mut loads, rate);
        for job in loads {
            self.entries
                .insert(job.file.to_owned(), job.entry.expect("all load jobs ran"));
        }
        for (file, entry) in &mut self.entries {
            let transforms = transforms.get(file.as_str());
            entry.prepared.retain(|&(_, transform), _| {
                transforms.is_some_and(|used| used.contains(&transform))
            });
            if let Some(pcm) = entry.pcm(rate) {
                for &transform in transforms.into_iter().flatten() {
                    pool.insert_prepared(
                        file.clone(),
                        transform,
                        Arc::clone(&entry.prepared[&(rate, transform)]),
                    );
                }
                pool.insert(file.clone(), Arc::clone(pcm));
            }
        }
        pool
    }

    pub(crate) fn preview<'a>(
        &mut self,
        patches: impl Iterator<Item = &'a Patch>,
        rate: u32,
    ) -> Result<AudioPool, CommandError> {
        let mut pool = AudioPool::default();
        for (file, _) in patches.flat_map(patch_samples) {
            if pool.get(file).is_none() {
                let pcm = self.load(file, rate).ok_or_else(|| {
                    CommandError::new(
                        "missing_audio",
                        format!("Cannot load sample {file:?}."),
                        "Restore the sample or use fast-forward sample set to replace it.",
                    )
                })?;
                pool.insert(file.to_owned(), pcm);
            }
        }
        Ok(pool)
    }

    fn locate(&self, file: &str) -> Option<(PathBuf, FileStamp)> {
        if file.starts_with("factory:") {
            // No embedded PCM is registered yet. Never resolve it as a project file.
            return None;
        }
        let path = self.folder.as_ref()?.join(file);
        let metadata = file_metadata(&path)?;
        Some((path, (metadata.modified().ok(), metadata.len())))
    }

    fn load(&mut self, file: &str, rate: u32) -> Option<Arc<Pcm>> {
        let Some((path, stamp)) = self.locate(file) else {
            self.entries.remove(file);
            return None;
        };
        let load = || CachedAudio::decode(&path, stamp);
        let entry = self.entries.entry(file.to_owned()).or_insert_with(load);
        if entry.stamp != stamp {
            *entry = load();
        }
        entry.prepare(rate, None).map(Arc::clone)
    }
}

/// Information about an audio file at its native sample rate.
#[derive(Debug, Deserialize, Serialize)]
pub struct AudioInfo {
    /// File name without its directory.
    pub file: String,
    /// Format identifier: `wav`, `flac`, `mp3` or `ogg`.
    pub format: String,
    /// Number of channels in the source.
    pub channels: u16,
    /// Frames per second.
    pub rate: u32,
    /// Number of frames, including encoder padding in MP3 files.
    pub frames: u64,
    /// Duration in seconds.
    pub seconds: f64,
}

/// An audio file could not be read or is outside the supported limits.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct MediaError(#[from] CommandError);

impl From<MediaError> for CommandError {
    fn from(error: MediaError) -> Self {
        error.0
    }
}

#[derive(Clone, Copy)]
enum Format {
    Wav,
    Flac,
    Mp3,
    Ogg,
}

impl Format {
    fn detect(prefix: &[u8], path: &Path) -> Option<Self> {
        if prefix.starts_with(b"RIFF") && prefix.get(8..12) == Some(b"WAVE") {
            Some(Self::Wav)
        } else if prefix.starts_with(b"fLaC") {
            Some(Self::Flac)
        } else if prefix.starts_with(b"OggS") {
            Some(Self::Ogg)
        } else if prefix.starts_with(b"ID3") || matches!(prefix, [0xff, 0xe0..=0xff, ..]) {
            Some(Self::Mp3)
        } else {
            match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
                "wav" => Some(Self::Wav),
                "flac" => Some(Self::Flac),
                "mp3" => Some(Self::Mp3),
                "ogg" | "oga" => Some(Self::Ogg),
                _ => None,
            }
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Ogg => "ogg",
        }
    }
}

type Reader = BufReader<File>;
struct Source(String);

pub(super) fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or_else(|| OsStr::new("<audio>"))
        .to_string_lossy()
}

impl Source {
    fn open(path: &Path) -> Result<(Self, Format, Reader), MediaError> {
        let source = Self(file_name(path).into_owned());
        let file = File::open(path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                CommandError::new(
                    "audio_not_found",
                    format!("audio file {} was not found.", source.0),
                    "Check the path to the audio file.",
                )
                .into()
            } else {
                source.unreadable(error)
            }
        })?;
        let mut reader = BufReader::new(file);
        let format = Format::detect(reader.fill_buf().map_err(|e| source.unreadable(e))?, path)
            .ok_or_else(|| source.unsupported_format())?;
        Ok((source, format, reader))
    }

    fn unsupported_format(&self) -> MediaError {
        self.unsupported("is not a WAV, FLAC, MP3 or Ogg Vorbis file.")
    }

    fn unsupported(&self, detail: &str) -> MediaError {
        CommandError::new(
            "unsupported_audio",
            format!("{} {detail}", self.0),
            "Convert it to WAV or FLAC first.",
        )
        .into()
    }

    fn unreadable(&self, error: impl Display) -> MediaError {
        CommandError::new(
            "unreadable_audio",
            format!("cannot read {}: {error}", self.0),
            "Check that the audio file is intact and readable.",
        )
        .into()
    }

    fn layout(&self, channels: u16, rate: u32) -> Result<(), MediaError> {
        if channels > 2 {
            return Err(self.unsupported(&format!(
                "has {channels} channels; Fast Forward reads mono and stereo."
            )));
        }
        if channels == 0 || rate == 0 {
            return Err(self.unreadable("invalid channel count or sample rate"));
        }
        Ok(())
    }

    fn length(&self, frames: u64, rate: u32) -> Result<(), MediaError> {
        let minute = 60 * u64::from(rate);
        if frames > LIMIT_MINUTES * minute {
            let minutes = frames.div_ceil(minute);
            return Err(CommandError::new(
                "audio_too_long",
                format!(
                    "{} is {minutes} minutes long; the limit is {LIMIT_MINUTES} minutes.",
                    self.0
                ),
                "Trim the file before importing it.",
            )
            .into());
        }
        Ok(())
    }
}

/// Reads audio metadata without decoding samples when a header supplies the length.
///
/// # Errors
/// Returns an error if the file cannot be read or exceeds a supported limit.
pub fn probe(path: &Path) -> Result<AudioInfo, MediaError> {
    read(path, false, None)
}

/// Decodes a file to stereo PCM at its native sample rate.
///
/// # Errors
/// Returns an error if the file cannot be read or exceeds a supported limit.
pub fn decode(path: &Path) -> Result<Pcm, MediaError> {
    let mut frames = Vec::new();
    let info = read(path, true, Some(&mut frames))?;
    Ok(Pcm {
        rate: info.rate,
        frames: frames.into_boxed_slice(),
    })
}

type LayoutAndLength = (u16, u32, u64);
type Frames = Vec<[f32; 2]>;

fn read(
    path: &Path,
    verify_samples: bool,
    output: Option<&mut Frames>,
) -> Result<AudioInfo, MediaError> {
    let (source, format, reader) = Source::open(path)?;
    let (channels, rate, frames) = match format {
        Format::Wav => lossless::wav(&source, reader, verify_samples, output)?,
        Format::Flac => lossless::flac(&source, reader, verify_samples, output)?,
        Format::Mp3 => read_mp3(&source, reader, output)?,
        Format::Ogg => ogg::read(&source, reader, output)?,
    };
    Ok(AudioInfo {
        file: source.0,
        format: format.name().into(),
        channels,
        rate,
        frames,
        seconds: frames as f64 / f64::from(rate),
    })
}

fn read_mp3(
    source: &Source,
    reader: Reader,
    mut output: Option<&mut Frames>,
) -> Result<LayoutAndLength, MediaError> {
    let mut decoder = Decoder::new();
    let mut samples = [0.0_f32; MAX_SAMPLES_PER_FRAME];
    let mut layout = None;
    let mut frames = 0;
    let mut result = Ok(());
    for_each_frame_reader(reader, |frame| {
        if frame.layer != 3 {
            result = Err(source.unsupported_format());
            return ControlFlow::Break(());
        }
        if layout.is_none() && VbrTag::parse(frame.data).is_some() {
            return ControlFlow::Continue(());
        }
        match decoder.decode(frame.data, &mut samples).1 {
            Ok(info) => {
                let current = (u16::from(info.channels.num()), info.sample_rate);
                if *layout.get_or_insert(current) != current {
                    result = Err(source.unreadable("MP3 changes channel count or sample rate"));
                    return ControlFlow::Break(());
                }
                frames += info.samples_produced as u64;
                result = source.length(frames, info.sample_rate);
                if result.is_err() {
                    return ControlFlow::Break(());
                }
                if let Some(output) = output.as_deref_mut() {
                    let count = info.samples_produced * usize::from(current.0);
                    extend_interleaved(output, &samples[..count], current.0);
                }
                ControlFlow::Continue(())
            }
            Err(DecodeError::ReservoirUnavailable(_)) => ControlFlow::Continue(()),
            Err(error) => {
                result = Err(source.unreadable(error));
                ControlFlow::Break(())
            }
        }
    })
    .map_err(|e| source.unreadable(e))?;
    result?;
    let (channels, rate) = layout.ok_or_else(|| source.unreadable("no MP3 audio frames found"))?;
    Ok((channels, rate, frames))
}

fn extend_interleaved(output: &mut Frames, samples: &[f32], channels: u16) {
    let clip = |sample: f32| sample.clamp(-1.0, 1.0);
    if channels == 1 {
        output.extend(samples.iter().map(|&sample| [clip(sample); 2]));
    } else {
        let (stereo, _) = samples.as_chunks::<2>();
        output.extend(
            stereo
                .iter()
                .map(|&[left, right]| [clip(left), clip(right)]),
        );
    }
}

#[cfg(test)]
mod tests {
    use ff_core::{CatalogEntry, CatalogPayload, Command, Document, Project};

    use super::{Arc, AudioCache, fs, prepare_for_project, sampler_references};

    #[test]
    fn shifted_buffers_are_shared_retained_by_use_and_invalidated_by_source_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.ffp");
        let source = dir.path().join("tone.wav");
        fs::write(&source, include_bytes!("../tests/fixtures/tone-mono.wav")).unwrap();
        let mut doc = Document::new(Project::new("pitch cache"));
        let mut import = Command::parse_text("audio import", &[source.to_str().unwrap()]).unwrap();
        prepare_for_project(&mut import, Some(dir.path()), doc.project()).unwrap();
        doc.execute(import).unwrap();
        for (name, args) in [
            ("audio pitch", &["c1", "7"][..]),
            ("clip copy", &["c1", "4"]),
        ] {
            doc.execute(Command::parse_text(name, args).unwrap())
                .unwrap();
        }
        let audio = |project: &Project, index: usize| {
            project.tracks()[0].clips()[index].audio().unwrap().clone()
        };
        let first = audio(doc.project(), 0);
        let second = audio(doc.project(), 1);
        let mut cache = AudioCache::default();
        cache.set_project_path(Some(&path));
        let pool = cache.sync(doc.project(), 48_000);
        let tempo = doc.project().tempo();
        let shifted = pool.clip(&first, tempo).unwrap();
        assert!(Arc::ptr_eq(shifted, pool.clip(&second, tempo).unwrap()));
        assert!(!Arc::ptr_eq(shifted, pool.get(first.file()).unwrap()));
        let other_rate = cache.sync(doc.project(), 44_100);
        assert_eq!(other_rate.clip(&first, tempo).unwrap().rate, 44_100);
        let warm = cache.sync(doc.project(), 48_000);
        assert!(Arc::ptr_eq(shifted, warm.clip(&first, tempo).unwrap()));

        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(dir.path().join(first.file()), spec).unwrap();
        for _ in 0..12_000 {
            wav.write_sample(0_i16).unwrap();
        }
        wav.finalize().unwrap();
        let updated = cache.sync(doc.project(), 48_000);
        let fresh = updated.clip(&first, tempo).unwrap();
        assert!(!Arc::ptr_eq(shifted, fresh));
        assert_eq!(fresh.frames.len(), 12_000);

        for clip in ["c1", "c2"] {
            doc.execute(Command::parse_text("audio pitch", &[clip, "0"]).unwrap())
                .unwrap();
        }
        let cleared = cache.sync(doc.project(), 48_000);
        assert!(cleared.get(first.file()).is_some());
        assert!(cleared.clip(&first, tempo).is_none());
        assert!(cache.entries[first.file()].prepared.is_empty());
    }

    #[test]
    fn shadowed_factory_sampler_media_is_used_only_by_the_factory_track() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("growth.ffp");
        fs::write(
            &path,
            include_bytes!("../../ff-core/tests/fixtures/pre-growth.ffp"),
        )
        .unwrap();
        let mut document = Document::new(Project::load(&path).unwrap());
        let mut edit = |name, args: &[&str]| {
            document
                .execute(Command::parse_text(name, args).unwrap())
                .unwrap()
        };
        edit("block add", &["pad", "sampler", "--id", "sample1"]);
        edit("block set", &["pad", "sample1.sample", "audio/local.wav"]);
        let local = document.project().resolve_sound("pad").unwrap();
        let mut factory_graph = Document::new(document.project().clone());
        factory_graph
            .execute(
                Command::parse_text("block set", &["pad", "sample1.sample", "audio/factory.wav"])
                    .unwrap(),
            )
            .unwrap();
        let factory = CatalogEntry {
            payload: CatalogPayload::Patch(factory_graph.project().patch("pad").unwrap()),
            ..document.project().resolve_sound("factory:pad").unwrap()
        };
        let files = |project| {
            sampler_references(project, [local, factory].into_iter())
                .map(|(file, _, _)| file)
                .collect::<Vec<_>>()
        };
        assert_eq!(files(document.project()), ["audio/local.wav"]);

        let mut assigned = Document::new(document.project().clone());
        assigned
            .execute(Command::parse_text("track patch", &["t1", "factory:pad"]).unwrap())
            .unwrap();
        assert_eq!(
            files(assigned.project()),
            ["audio/local.wav", "audio/factory.wav"]
        );

        let mut mapped = Document::new(document.project().clone());
        for (name, args) in [
            ("kit new", &["beats"][..]),
            ("kit pad set", &["beats", "36", "factory:pad"]),
            ("kit pad set", &["beats", "38", "factory:pad"]),
            ("track patch", &["t1", "beats"]),
        ] {
            mapped
                .execute(Command::parse_text(name, args).unwrap())
                .unwrap();
        }
        assert_eq!(
            files(mapped.project()),
            ["audio/local.wav", "audio/factory.wav"]
        );
    }
}
