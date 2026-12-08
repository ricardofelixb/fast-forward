#[cfg(test)]
mod tests;

// The optimized SA3 runtime uses runtime.py's length-dependent distribution shift.
pub(super) fn schedule(latents: usize) -> [f32; 9] {
    let fraction = (latents.clamp(256, 4096) - 256) as f32 / (4096.0 - 256.0);
    let weight = (-0.5 - 0.65 * fraction).exp();
    std::array::from_fn(|step| {
        let t = (8 - step) as f32 / 8.0;
        t / (t + weight * (1.0 - t))
    })
}

pub(super) fn pingpong(
    x: &mut [f32],
    velocity: &[f32],
    t: f32,
    next: f32,
    guide: impl FnOnce(&mut [f32]),
    mut noise: impl FnMut() -> f32,
) {
    for (value, &v) in x.iter_mut().zip(velocity) {
        *value -= t * v;
    }
    guide(x);
    if next > 0.0 {
        for value in x {
            *value = (1.0 - next) * *value + next * noise();
        }
    }
}

// APG=1: guide with only the component orthogonal to the conditioned estimate.
pub(super) fn guidance(cond: &mut [f32], uncond: &[f32], cfg: f32) {
    let (square, dot) = cond
        .iter()
        .zip(uncond)
        .fold((0.0, 0.0), |(square, dot), (&c, &u)| {
            (c.mul_add(c, square), c.mul_add(c - u, dot))
        });
    let projection = dot / square.max(1e-16);
    for (c, &u) in cond.iter_mut().zip(uncond) {
        *c += (cfg - 1.0) * ((*c - u) - projection * *c);
    }
}
