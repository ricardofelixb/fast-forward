//! Vorbis duration comes from the final Ogg page, not from decoding packets.

use std::io::Read;

use lewton::header::read_header_ident;

use super::{MediaError, Reader, Source};

pub(super) fn probe(source: &Source, mut reader: Reader) -> Result<(u16, u32, u64), MediaError> {
    let mut layout = None;
    let mut serial = None;
    let mut frames = 0_u64;
    let mut position = 0;
    let size = reader
        .get_ref()
        .metadata()
        .map_err(|e| source.unreadable(e))?
        .len();
    while position < size {
        // A page is a fixed header, a lacing table, then the packet data.
        let mut header = [0; 27];
        reader
            .read_exact(&mut header)
            .map_err(|e| source.unreadable(e))?;
        let [
            b'O',
            b'g',
            b'g',
            b'S',
            0,
            flags,
            granule @ ..,
            serial_0,
            serial_1,
            serial_2,
            serial_3,
            _,
            _,
            _,
            _,
            _,
            _,
            _,
            _,
            segments,
        ] = header
        else {
            return Err(source.unreadable("invalid Ogg page header"));
        };
        let page_serial = u32::from_le_bytes([serial_0, serial_1, serial_2, serial_3]);
        let mut lacing = [0; 255];
        let lacing = &mut lacing[..usize::from(segments)];
        reader
            .read_exact(lacing)
            .map_err(|e| source.unreadable(e))?;
        let mut payload = lacing.iter().map(|&length| u16::from(length)).sum::<u16>();
        position += 27 + u64::from(segments) + u64::from(payload);
        if position > size {
            return Err(source.unreadable("truncated Ogg page"));
        }
        if serial.is_none() && flags & 2 != 0 {
            // Vorbis places its 30-byte identification packet on its own first page.
            let mut ident = [0; 30];
            let count = payload.min(30);
            reader
                .read_exact(&mut ident[..usize::from(count)])
                .map_err(|e| source.unreadable(e))?;
            payload -= count;
            if !ident.starts_with(b"\x01vorbis") {
                return Err(source.unsupported_format());
            }
            let ident = read_header_ident(&ident[..usize::from(count)])
                .map_err(|e| source.unreadable(e))?;
            let current = (u16::from(ident.audio_channels), ident.audio_sample_rate);
            source.layout(current.0, current.1)?;
            if *layout.get_or_insert(current) != current {
                return Err(source.unreadable("Vorbis changes channel count or sample rate"));
            }
            serial = Some(page_serial);
        }
        if serial != Some(page_serial) {
            return Err(source.unreadable("unexpected Ogg logical stream"));
        }
        if flags & 4 != 0 {
            serial = None;
            frames = frames
                .checked_add(u64::from_le_bytes(granule))
                .ok_or_else(|| source.unreadable("invalid Ogg granule position"))?;
            if let Some((_, rate)) = layout {
                source.length(frames, rate)?;
            }
        }
        reader
            .seek_relative(i64::from(payload))
            .map_err(|e| source.unreadable(e))?;
    }
    if serial.is_some() {
        return Err(source.unreadable("missing final Ogg page"));
    }
    let (channels, rate) =
        layout.ok_or_else(|| source.unreadable("missing Vorbis identification header"))?;
    Ok((channels, rate, frames))
}
