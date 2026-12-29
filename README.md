# kernkit

Visual pair-kerning workbench for the [Barian font](https://github.com/reficulgr) (Rust + egui, sibling of fontkit) — usable for ordinary fonts too.

- **Top box**: type/paste text (Greek). Tab/Esc defocuses the editor.
- **Canvas**: the text set with the real shaping engine (rustybuzz; the font's own `kern` feature is disabled so this app's table is the single source).
- **←/→** walk the pair boundaries (highlighted). **Click** to place the cursor at the nearest boundary.
- **Alt+← / Alt+→** nudge the current boundary (negative = tighter) by ±5; **Alt+Shift** = ±20. Twin glyph families (ι/η/ύ sign variants …) share the value automatically.
- **Alphasyllabary mode** (checkbox, on by default): the cursor operates on syllables (letter + its vowel signs) instead of raw glyph pairs. A syllable boundary is stored on the whole context `(base, sign, next)` so `κα|μ` and `λα|μ` stay independent; it is written as `pos BASE SIGN NEXT VALUE;` and the companion build turns that into OpenType contextual (chained) kerning.
- **Bake**: "Bake to font" button / **Ctrl+S** / automatic on quit — rebuilds the TTF with the current pairs and reinstalls it (script location is inferred from the kerning file's directory: `scripts/build_font.py`, output `out/Barian.ttf`).
- **F5** reload the font from disk.
- Every change is written instantly to the kerning file (`kerning.fea`):

```
feature kern {
  pos d m 40;          # plain glyph pair
  pos k sg_a m 40;     # syllable boundary: base, sign, next
} kern;
```

Run: `kernkit [font.ttf] [kerning.fea]`
Defaults: `/home/reficulgr/Work/barian-font/out/Barian.ttf` and `…/kerning.fea`.

## Build

```
cargo build --release
cargo test
```

Requires `egui`/`eframe` 0.38, `rustybuzz`, `ttf-parser`, `lyon`. Text editing uses a system Greek font (via `fc-match sans:lang=el`); the canvas draws the font's own outlines.

## License

MIT — see LICENSE.
