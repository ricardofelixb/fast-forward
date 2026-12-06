// The installed-library smoke test reads this same expected subset.
// A family marks a voice added in the library expansion.
pub(super) struct Voice {
    pub name: &'static str,
    pub category: &'static str,
    pub family: Option<&'static str>,
    pub pitch: u8,
}

pub(super) fn voices() -> impl Iterator<Item = Voice> {
    include_str!("factory_voices.tsv")
        .lines()
        .skip(1)
        .map(|row| {
            let [name, category, family, pitch] =
                <[_; 4]>::try_from(row.split('\t').collect::<Vec<_>>())
                    .expect("each factory test fixture row has four columns");
            Voice {
                name,
                category,
                family: (!family.is_empty()).then_some(family),
                pitch: pitch
                    .parse()
                    .expect("the factory test pitch is a MIDI number"),
            }
        })
}
