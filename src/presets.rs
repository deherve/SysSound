use crate::app::EQ_BANDS;

// Flat .. Soft: ESTIMATED gains (dB) from FxSound-style names. Last 12 (70's .. Trap): real curves read from FxSound's
// Factsoft/*.fac files, resampled (log-frequency interpolation) onto our 10 bands (centres = FxSound's default ones).
pub const BUILTIN: [(&str, [f32; EQ_BANDS]); 26] = [
    ("Flat", [0.0; 10]),
    ("Bass Boost", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Bass Reducer", [-6.0, -5.0, -4.0, -2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble Boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 3.0, 5.0, 6.0, 6.0]),
    ("Treble Reducer", [0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -3.0, -5.0, -6.0, -6.0]),
    ("Vocal Booster", [-2.0, -2.0, -1.0, 1.0, 3.0, 4.0, 4.0, 2.0, 0.0, -1.0]),
    ("Club", [0.0, 0.0, 2.0, 3.0, 3.0, 3.0, 2.0, 0.0, 0.0, 0.0]),
    ("Dance", [6.0, 4.0, 2.0, 0.0, 0.0, -2.0, -4.0, -4.0, 0.0, 0.0]),
    ("Gaming", [4.0, 3.0, 1.0, 0.0, 1.0, 2.0, 3.0, 4.0, 3.0, 2.0]),
    ("Headphones", [4.0, 3.0, 1.0, -2.0, -1.0, 1.0, 3.0, 5.0, 6.0, 6.0]),
    ("Live", [-3.0, 0.0, 2.0, 3.0, 3.0, 3.0, 2.0, 1.0, 1.0, 1.0]),
    ("Movie", [4.0, 3.0, 1.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.0, 2.0]),
    ("Rock", [5.0, 4.0, 3.0, 1.0, -1.0, -1.0, 1.0, 3.0, 4.0, 5.0]),
    ("Soft", [3.0, 2.0, 1.0, 0.0, -1.0, -2.0, -1.0, 1.0, 3.0, 4.0]),
    ("70's", [0.0, 2.0, 1.5, 2.0, 1.0, 0.5, 0.5, 1.5, -1.0, -1.0]),
    ("80's", [0.0, 2.0, 1.5, 2.0, 1.0, 0.5, 0.5, 1.5, -1.0, -1.0]),
    ("Alternative Rock", [4.5, 0.0, 1.0, 2.0, -0.5, -1.0, 0.0, -1.0, -1.5, 0.0]),
    ("Classic Rock", [0.0, 2.0, 1.5, 2.0, 1.0, 0.5, 0.5, 1.5, -1.0, -1.0]),
    ("Classical", [4.5, 0.0, 1.0, 2.0, -0.5, -1.0, 0.0, -1.0, -1.5, 0.0]),
    ("Jazz", [4.5, 0.0, 1.0, 2.0, -0.5, -1.0, 0.0, -1.0, -1.5, 0.0]),
    ("Metal", [2.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
    ("Modern Country", [0.0, 2.0, 2.0, 2.0, 1.0, 0.5, 0.5, 1.5, -1.0, -1.0]),
    ("Modern Rock", [2.0, 0.0, 0.0, -1.0, -2.5, -3.0, -3.0, -2.0, -1.0, 0.0]),
    ("Pop", [2.0, 0.0, 0.0, -1.0, -2.5, -3.0, -3.0, -2.0, -1.0, 0.0]),
    ("R&B", [2.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
    ("Trap", [0.0, 1.5, 2.0, 2.0, 1.0, 0.5, 0.5, 1.5, -1.0, -1.0]),
];

fn path() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("APPDATA")?).join("SysSound").join("presets.txt"))
}

pub type Preset = (String, [f32; EQ_BANDS]);

/// Built-ins first, then custom ones from disk (one per line: name|g1,...,g10).
pub fn load() -> Vec<Preset> {
    let mut v: Vec<Preset> = BUILTIN.iter().map(|(n, g)| (n.to_string(), *g)).collect();
    let txt = path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    for l in txt.lines() {
        if let Some((n, g)) = l.split_once('|') {
            let g: Vec<f32> = g.split(',').filter_map(|x| x.parse().ok()).collect();
            if let (Ok(g), false) = (<[f32; EQ_BANDS]>::try_from(g), n.is_empty()) {
                v.push((n.to_string(), g));
            }
        }
    }
    v
}

pub fn save(custom: &[Preset]) {
    if let Some(p) = path() {
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let t: String = custom
            .iter()
            .map(|(n, g)| format!("{}|{}\n", n.replace('|', " "), g.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")))
            .collect();
        let _ = std::fs::write(p, t);
    }
}
