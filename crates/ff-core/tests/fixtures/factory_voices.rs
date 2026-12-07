// The installed-library smoke test reads this same list.
pub(super) struct Voice {
    pub name: &'static str,
    pub category: &'static str,
    pub pitch: u8,
}

pub(super) fn voices() -> impl Iterator<Item = Voice> {
    include_str!("factory_voices.tsv")
        .lines()
        .skip(1)
        .map(|row| {
            let [name, category, pitch] = <[_; 3]>::try_from(row.split('\t').collect::<Vec<_>>())
                .expect("each factory test fixture row has three columns");
            Voice {
                name,
                category,
                pitch: pitch
                    .parse()
                    .expect("the factory test pitch is a MIDI number"),
            }
        })
}
