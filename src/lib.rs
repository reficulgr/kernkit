// kernkit — visual pair-kerning workbench for the Barian font.
//
// Pure logic lives here (kerning table, fea file format, twin families) so it
// can be unit-tested without a display. The window lives in main.rs.

use std::collections::BTreeMap;
use std::path::Path;

pub const DEFAULT_FONT: &str = "/home/reficulgr/Work/barian-font/out/Barian.ttf";
pub const DEFAULT_FEA: &str = "/home/reficulgr/Work/barian-font/kerning.fea";

/// Glyph-name twin families: identical shapes under different names, made by
/// the Barian build (variants of the vowel signs). Kerning one member applies
/// to all of them so a pair never needs fixing half a dozen times.
pub const TWIN_GROUPS: &[&[&str]] = &[
    &[
        "sg_i", "sg_i_u", "sg_i_u_dial", "sg_i_eta", "sg_i_tonos", "sg_i_dial",
    ],
    &["sg_o", "sg_o_omega", "sg_o_tonos", "sg_o_wtonos"],
    &["sg_a", "sg_a_tonos"],
    &["sg_e", "sg_e_tonos"],
];

/// All names that share a value with `name` (itself included).
pub fn expand(name: &str) -> Vec<String> {
    for g in TWIN_GROUPS {
        if g.contains(&name) {
            return g.iter().map(|s| s.to_string()).collect();
        }
    }
    vec![name.to_string()]
}

fn snap(v: f64) -> f64 {
    v.round()
}

/// Pair -> value table. Value 0 is absence. Keys are glyph-pair names.
/// Contextual (alphasyllabary) entries key on the whole syllable boundary:
/// (base, sign, next) — so `κα|μ` and `λα|μ` no longer collide on the sign.
#[derive(Default, Clone)]
pub struct KernTable {
    map: BTreeMap<(String, String), f64>,
    ctx: BTreeMap<(String, String, String), f64>,
}

impl KernTable {
    pub fn get(&self, l: &str, r: &str) -> f64 {
        *self
            .map
            .get(&(l.to_string(), r.to_string()))
            .unwrap_or(&0.0)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Set pair (l, r) to `v`, expanding both sides across their twin families.
    pub fn set(&mut self, l: &str, r: &str, v: f64) {
        let v = snap(v);
        for a in expand(l) {
            for b in expand(r) {
                if v == 0.0 {
                    self.map.remove(&(a.clone(), b.clone()));
                } else {
                    self.map.insert((a.clone(), b), v);
                }
            }
        }
    }

    pub fn adjust(&mut self, l: &str, r: &str, delta: f64) {
        let cur = self.get(l, r);
        self.set(l, r, cur + delta);
    }

    /// Contextual syllable-boundary value: (base, sign, next) -> v.
    pub fn get_ctx(&self, base: &str, sign: &str, next: &str) -> f64 {
        *self
            .ctx
            .get(&(base.to_string(), sign.to_string(), next.to_string()))
            .unwrap_or(&0.0)
    }

    /// Set (base, sign, next); the sign expands across its twin family.
    pub fn set_ctx(&mut self, base: &str, sign: &str, next: &str, v: f64) {
        let v = snap(v);
        for s in expand(sign) {
            if v == 0.0 {
                self.ctx.remove(&(base.to_string(), s, next.to_string()));
            } else {
                self.ctx
                    .insert((base.to_string(), s, next.to_string()), v);
            }
        }
    }

    pub fn adjust_ctx(&mut self, base: &str, sign: &str, next: &str, delta: f64) {
        let cur = self.get_ctx(base, sign, next);
        self.set_ctx(base, sign, next, cur + delta);
    }

    pub fn ctx_len(&self) -> usize {
        self.ctx.len()
    }

    /// Parse the `kerning.fea` format. Lines:
    ///   pos LEFT RIGHT VALUE;            (plain glyph pair)
    ///   pos BASE SIGN NEXT VALUE;         (contextual syllable boundary)
    /// Comments and structural lines are ignored.
    pub fn parse(text: &str) -> Self {
        let mut t = KernTable::default();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let toks: Vec<&str> = line.split_whitespace().collect();
            if toks.len() < 4 || toks[0] != "pos" {
                continue;
            }
            let clean: Vec<&str> = toks[1..]
                .iter()
                .map(|s| s.trim_end_matches(';'))
                .filter(|s| !s.is_empty())
                .collect();
            let Some(v) = clean.last().and_then(|s| s.parse::<f64>().ok()) else {
                continue;
            };
            let v = snap(v);
            if v == 0.0 {
                continue;
            }
            match clean.len() {
                3 => {
                    // pos L R V;
                    t.map.insert((clean[0].to_string(), clean[1].to_string()), v);
                }
                4 => {
                    // pos BASE SIGN NEXT V;
                    t.ctx.insert(
                        (
                            clean[0].to_string(),
                            clean[1].to_string(),
                            clean[2].to_string(),
                        ),
                        v,
                    );
                }
                _ => {}
            }
        }
        t
    }

    /// Serialize as the exact `kerning.fea` the Barian build includes.
    pub fn to_fea(&self) -> String {
        let mut s = String::from(
            "# Barian kerning pairs — written by kernkit.\n\
             # pos LEFT RIGHT VALUE;          pair kerning (font units, negative = tighter)\n\
             # pos BASE SIGN NEXT VALUE;      syllable boundary (alphasyllabary)\n\
             feature kern {\n",
        );
        for ((l, r), v) in &self.map {
            s.push_str(&format!("  pos {l} {r} {};\n", fmt_num(*v)));
        }
        for ((b, sign, n), v) in &self.ctx {
            s.push_str(&format!("  pos {b} {sign} {n} {};\n", fmt_num(*v)));
        }
        s.push_str("} kern;\n");
        s
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(t) => Ok(Self::parse(&t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("read {}: {e}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        std::fs::write(path, self.to_fea()).map_err(|e| format!("write {}: {e}", path.display()))
    }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut t = KernTable::default();
        t.set("d", "m", 40.0);
        t.set("b", "th", -35.0);
        let fea = t.to_fea();
        let back = KernTable::parse(&fea);
        assert_eq!(back.get("d", "m"), 40.0);
        assert_eq!(back.get("b", "th"), -35.0);
        assert_eq!(back.get("d", "b"), 0.0);
        assert_eq!(back.len(), 2);
    }

    #[test]
    fn parse_tolerates_noise() {
        let txt = "# comment\nfeature kern {\n  pos d m 40;  # tail\n\n} kern;\n";
        let t = KernTable::parse(txt);
        assert_eq!(t.get("d", "m"), 40.0);
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn twins_share_values() {
        let mut t = KernTable::default();
        t.set("sg_i", "m", 60.0);
        assert_eq!(t.get("sg_i", "m"), 60.0);
        assert_eq!(t.get("sg_i_eta", "m"), 60.0);
        assert_eq!(t.get("sg_i_tonos", "m"), 60.0);
        assert_eq!(t.get("sg_o", "m"), 0.0);
        assert_eq!(t.len(), 6);
        // back to zero removes every member
        t.set("sg_i", "m", 0.0);
        assert_eq!(t.len(), 0);
    }

    #[test]
    fn adjust_snaps_to_whole_units() {
        let mut t = KernTable::default();
        t.adjust("d", "m", 5.0);
        t.adjust("d", "m", -20.0);
        assert_eq!(t.get("d", "m"), -15.0);
    }

    #[test]
    fn contextual_keys_do_not_collide() {
        let mut t = KernTable::default();
        t.set_ctx("k", "sg_a", "m", 40.0);
        assert_eq!(t.get_ctx("k", "sg_a_tonos", "m"), 40.0); // twin sign
        assert_eq!(t.get_ctx("l", "sg_a", "m"), 0.0); // different base: untouched
        assert_eq!(t.get("sg_a", "m"), 0.0); // not a plain pair
        let back = KernTable::parse(&t.to_fea());
        assert_eq!(back.get_ctx("k", "sg_a", "m"), 40.0);
        assert!(back.is_empty());
        t.set_ctx("k", "sg_a", "m", 0.0);
        assert_eq!(t.ctx_len(), 0);
    }
}
