//! The comments document as a PDF, written here (no PDFKit, PDFium or fonts needed, so every app
//! makes the same file, offline): PDF's standard fonts (Helvetica and Times, not embedded; every
//! viewer has them or metric-compatible ones), their widths below for breaking lines. Text in
//! WinAnsi (Latin, Western European), Greek letters and common math signs from the Symbol font;
//! other characters as their nearest plain letter, else "?". A4 or US Letter, page numbers at the
//! foot of each page.

use super::Block;

// Advance widths (1/1000 em) of WinAnsi codes 32–255, from the fonts' metrics.
const HELVETICA: [u16; 224] = [278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0, 744, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0, 0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667, 278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333, 400, 549, 333, 333, 333, 576, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278, 556, 556, 556, 556, 556, 556, 556, 549, 611, 556, 556, 556, 556, 500, 556, 500];
const HELVETICA_BOLD: [u16; 224] = [278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, 0, 744, 0, 278, 556, 500, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0, 0, 278, 278, 500, 500, 350, 556, 1000, 333, 1000, 556, 333, 944, 0, 500, 667, 278, 333, 556, 556, 556, 556, 280, 556, 333, 737, 370, 556, 584, 333, 737, 333, 400, 549, 333, 333, 333, 576, 556, 278, 333, 333, 365, 556, 834, 834, 834, 611, 722, 722, 722, 722, 722, 722, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556, 556, 556, 889, 556, 556, 556, 556, 556, 278, 278, 278, 278, 611, 611, 611, 611, 611, 611, 611, 549, 611, 611, 611, 611, 611, 556, 611, 556];
const HELVETICA_OBLIQUE: [u16; 224] = [278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0, 744, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0, 0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667, 278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333, 400, 549, 333, 333, 333, 576, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611, 556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278, 556, 556, 556, 556, 556, 556, 556, 549, 611, 556, 556, 556, 556, 500, 556, 500];
const TIMES_ROMAN: [u16; 224] = [250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541, 0, 744, 0, 333, 500, 444, 1000, 500, 500, 333, 1000, 556, 333, 889, 0, 611, 0, 0, 333, 333, 444, 444, 350, 500, 1000, 333, 980, 389, 333, 722, 0, 444, 722, 250, 333, 500, 500, 500, 500, 200, 500, 333, 760, 276, 500, 564, 333, 760, 333, 400, 549, 300, 300, 333, 576, 453, 250, 333, 300, 310, 500, 750, 750, 750, 444, 722, 722, 722, 722, 722, 722, 889, 667, 611, 611, 611, 611, 333, 333, 333, 333, 722, 722, 722, 722, 722, 722, 722, 564, 722, 722, 722, 722, 722, 722, 556, 500, 444, 444, 444, 444, 444, 444, 667, 444, 444, 444, 444, 444, 278, 278, 278, 278, 500, 500, 500, 500, 500, 500, 500, 549, 500, 500, 500, 500, 500, 500, 500, 500];
const TIMES_BOLD: [u16; 224] = [250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 930, 722, 667, 722, 722, 667, 611, 778, 778, 389, 500, 778, 667, 944, 722, 778, 611, 778, 722, 556, 667, 722, 722, 1000, 722, 722, 667, 333, 278, 333, 581, 500, 333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556, 278, 833, 556, 500, 556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520, 0, 744, 0, 333, 500, 500, 1000, 500, 500, 333, 1000, 556, 333, 1000, 0, 667, 0, 0, 333, 333, 500, 500, 350, 500, 1000, 333, 1000, 389, 333, 722, 0, 444, 722, 250, 333, 500, 500, 500, 500, 220, 500, 333, 747, 300, 500, 570, 333, 747, 333, 400, 549, 300, 300, 333, 576, 540, 250, 333, 300, 330, 500, 750, 750, 750, 500, 722, 722, 722, 722, 722, 722, 1000, 722, 667, 667, 667, 667, 389, 389, 389, 389, 722, 722, 778, 778, 778, 778, 778, 570, 778, 722, 722, 722, 722, 722, 611, 556, 500, 500, 500, 500, 500, 500, 722, 444, 444, 444, 444, 444, 278, 278, 278, 278, 500, 556, 500, 500, 500, 500, 500, 549, 500, 556, 556, 556, 556, 500, 556, 500];
const TIMES_ITALIC: [u16; 224] = [250, 333, 420, 500, 500, 833, 778, 214, 333, 333, 500, 675, 250, 333, 250, 278, 500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 675, 675, 675, 500, 920, 611, 611, 667, 722, 611, 611, 722, 722, 333, 444, 667, 556, 833, 667, 722, 611, 722, 611, 500, 556, 722, 611, 833, 611, 556, 556, 389, 278, 389, 422, 500, 333, 500, 500, 444, 500, 444, 278, 500, 500, 278, 278, 444, 278, 722, 500, 500, 500, 500, 389, 389, 278, 500, 444, 667, 444, 444, 389, 400, 275, 400, 541, 0, 744, 0, 333, 500, 556, 889, 500, 500, 333, 1000, 500, 333, 944, 0, 556, 0, 0, 333, 333, 556, 556, 350, 500, 889, 333, 980, 389, 333, 667, 0, 389, 556, 250, 389, 500, 500, 500, 500, 275, 500, 333, 760, 276, 500, 675, 333, 760, 333, 400, 549, 300, 300, 333, 576, 523, 250, 333, 300, 310, 500, 750, 750, 750, 500, 611, 611, 611, 611, 611, 611, 889, 667, 611, 611, 611, 611, 333, 333, 333, 333, 722, 667, 722, 722, 722, 722, 722, 675, 722, 722, 722, 722, 722, 556, 611, 500, 500, 500, 500, 500, 500, 500, 667, 444, 444, 444, 444, 444, 278, 278, 278, 278, 500, 500, 500, 500, 500, 500, 500, 549, 500, 500, 500, 500, 500, 444, 500, 444];
const SYMBOL: [(char, u8, u16); 93] = [('\u{391}', 0x41, 722), ('\u{392}', 0x42, 667), ('\u{3a7}', 0x43, 722), ('\u{394}', 0x44, 612), ('\u{395}', 0x45, 611), ('\u{3a6}', 0x46, 763), ('\u{393}', 0x47, 603), ('\u{397}', 0x48, 722), ('\u{399}', 0x49, 333), ('\u{39a}', 0x4b, 722), ('\u{39b}', 0x4c, 686), ('\u{39c}', 0x4d, 889), ('\u{39d}', 0x4e, 722), ('\u{39f}', 0x4f, 722), ('\u{3a0}', 0x50, 768), ('\u{398}', 0x51, 741), ('\u{3a1}', 0x52, 556), ('\u{3a3}', 0x53, 592), ('\u{3a4}', 0x54, 611), ('\u{3a5}', 0x55, 690), ('\u{3a9}', 0x57, 768), ('\u{39e}', 0x58, 645), ('\u{3a8}', 0x59, 795), ('\u{396}', 0x5a, 611), ('\u{3b1}', 0x61, 631), ('\u{3b2}', 0x62, 549), ('\u{3c7}', 0x63, 549), ('\u{3b4}', 0x64, 494), ('\u{3b5}', 0x65, 439), ('\u{3c6}', 0x66, 521), ('\u{3b3}', 0x67, 411), ('\u{3b7}', 0x68, 603), ('\u{3b9}', 0x69, 329), ('\u{3d5}', 0x6a, 603), ('\u{3ba}', 0x6b, 549), ('\u{3bb}', 0x6c, 549), ('\u{3bc}', 0x6d, 576), ('\u{3bd}', 0x6e, 521), ('\u{3bf}', 0x6f, 549), ('\u{3c0}', 0x70, 549), ('\u{3b8}', 0x71, 521), ('\u{3c1}', 0x72, 549), ('\u{3c3}', 0x73, 603), ('\u{3c4}', 0x74, 439), ('\u{3c5}', 0x75, 576), ('\u{3d6}', 0x76, 713), ('\u{3c9}', 0x77, 686), ('\u{3be}', 0x78, 493), ('\u{3c8}', 0x79, 686), ('\u{3b6}', 0x7a, 494), ('\u{3c2}', 0x56, 439), ('\u{223c}', 0x7e, 549), ('\u{2264}', 0xa3, 549), ('\u{221e}', 0xa5, 713), ('\u{2265}', 0xb3, 549), ('\u{221d}', 0xb5, 713), ('\u{2202}', 0xb6, 494), ('\u{2260}', 0xb9, 549), ('\u{2261}', 0xba, 549), ('\u{2248}', 0xbb, 549), ('\u{2190}', 0xac, 987), ('\u{2191}', 0xad, 603), ('\u{2192}', 0xae, 987), ('\u{2193}', 0xaf, 603), ('\u{2194}', 0xab, 1042), ('\u{2212}', 0x2d, 549), ('\u{2211}', 0xe5, 713), ('\u{220f}', 0xd5, 823), ('\u{221a}', 0xd6, 549), ('\u{2208}', 0xce, 713), ('\u{2209}', 0xcf, 713), ('\u{2229}', 0xc7, 768), ('\u{222a}', 0xc8, 768), ('\u{2200}', 0x22, 713), ('\u{2203}', 0x24, 549), ('\u{2207}', 0xd1, 713), ('\u{222b}', 0xf2, 274), ('\u{2032}', 0xa2, 247), ('\u{2033}', 0xb2, 411), ('\u{22c5}', 0xd7, 250), ('\u{2205}', 0xc6, 823), ('\u{21d2}', 0xde, 987), ('\u{21d4}', 0xdb, 1042), ('\u{2282}', 0xcc, 713), ('\u{2283}', 0xc9, 713), ('\u{2286}', 0xcd, 713), ('\u{2287}', 0xca, 713), ('\u{2227}', 0xd9, 603), ('\u{2228}', 0xda, 603), ('\u{ac}', 0xd8, 713), ('\u{2234}', 0x5c, 863), ('\u{22a5}', 0x5e, 658), ('\u{2220}', 0xd0, 768)];

/// WinAnsi codes 128–159 (0: none).
const WIN_128: [u32; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019,
    0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Font {
    Helv,
    HelvBold,
    HelvOblique,
    Times,
    TimesBold,
    TimesItalic,
    Symbol,
}

impl Font {
    const ALL: [Font; 7] = [Font::Helv, Font::HelvBold, Font::HelvOblique, Font::Times, Font::TimesBold, Font::TimesItalic, Font::Symbol];
    fn base(self) -> &'static str {
        match self {
            Font::Helv => "Helvetica",
            Font::HelvBold => "Helvetica-Bold",
            Font::HelvOblique => "Helvetica-Oblique",
            Font::Times => "Times-Roman",
            Font::TimesBold => "Times-Bold",
            Font::TimesItalic => "Times-Italic",
            Font::Symbol => "Symbol",
        }
    }
    fn id(self) -> usize {
        Font::ALL.iter().position(|f| *f == self).unwrap() + 1
    }
    fn widths(self) -> &'static [u16; 224] {
        match self {
            Font::Helv => &HELVETICA,
            Font::HelvBold => &HELVETICA_BOLD,
            Font::HelvOblique => &HELVETICA_OBLIQUE,
            Font::Times | Font::Symbol => &TIMES_ROMAN,
            Font::TimesBold => &TIMES_BOLD,
            Font::TimesItalic => &TIMES_ITALIC,
        }
    }
}

/// The byte for a character in WinAnsi.
fn win_ansi(c: char) -> Option<u8> {
    let u = c as u32;
    match u {
        32..=126 | 160..=255 => Some(u as u8),
        _ => WIN_128.iter().position(|&w| w == u && w != 0).map(|i| 128 + i as u8),
    }
}

/// A character as (font, byte, width in 1/1000 em): in the text's font, else Symbol, else
/// its plain letter, else "?".
fn glyphs(c: char, font: Font, out: &mut Vec<(Font, u8, u16)>) {
    let c = match c {
        '\u{00A0}' | '\u{2002}'..='\u{200A}' | '\u{202F}' | '\t' => ' ',
        '\u{2010}' | '\u{2011}' => '-',
        '\u{2012}' => '–',
        '\u{2212}' => {
            if let Some(&(_, b, w)) = SYMBOL.iter().find(|s| s.0 == '\u{2212}') {
                out.push((Font::Symbol, b, w));
            }
            return;
        }
        '\u{00AD}' | '\u{200B}'..='\u{200D}' | '\u{FEFF}' => return,
        'μ' => 'µ',
        _ => c,
    };
    if let Some(b) = win_ansi(c) {
        out.push((font, b, font.widths()[b as usize - 32]));
        return;
    }
    if let Some(&(_, b, w)) = SYMBOL.iter().find(|s| s.0 == c) {
        out.push((Font::Symbol, b, w));
        return;
    }
    if c.is_control() || ('\u{0300}'..='\u{036F}').contains(&c) {
        return;
    }
    let plain = match c {
        'ﬀ' => "ff",
        'ﬁ' => "fi",
        'ﬂ' => "fl",
        'ﬃ' => "ffi",
        'ﬄ' => "ffl",
        '≲' => "<~",
        '≳' => ">~",
        '⁰' => "0",
        '¹' => "1",
        '²' => "2",
        '³' => "3",
        '⁴' => "4",
        '⁵' => "5",
        '⁶' => "6",
        '⁷' => "7",
        '⁸' => "8",
        '⁹' => "9",
        '₀' => "0",
        '₁' => "1",
        '₂' => "2",
        '₃' => "3",
        '₄' => "4",
        '₅' => "5",
        '₆' => "6",
        '₇' => "7",
        '₈' => "8",
        '₉' => "9",
        _ => "",
    };
    let plain = if plain.is_empty() { crate::export::ascii_fold(&c.to_string()) } else { plain.to_string() };
    let mut any = false;
    for p in plain.chars().filter(|p| win_ansi(*p).is_some() && *p != c) {
        let b = win_ansi(p).unwrap();
        out.push((font, b, font.widths()[b as usize - 32]));
        any = true;
    }
    if !any {
        out.push((font, b'?', font.widths()[b'?' as usize - 32]));
    }
}

#[derive(Clone, Copy)]
struct Style {
    font: Font,
    size: f64,
    leading: f64,
    grey: f64,
    before: f64,
    after: f64,
    indent: f64,
    keep_with_next: bool,
    bar: bool,
    rule: bool,
}

const fn style(font: Font, size: f64, leading: f64, grey: f64, before: f64, after: f64) -> Style {
    Style { font, size, leading, grey, before, after, indent: 0.0, keep_with_next: false, bar: false, rule: false }
}

/// A word set in one font and size (a word may be in pieces of several fonts).
#[derive(Clone)]
struct Word {
    glyphs: Vec<(Font, u8, u16)>,
    size: f64,
    space: f64,
}

impl Word {
    fn width(&self) -> f64 {
        self.glyphs.iter().map(|g| g.2 as f64).sum::<f64>() * self.size / 1000.0
    }
}

fn words(text: &str, font: Font, size: f64) -> Vec<Word> {
    let sp = font.widths()[0] as f64 * size / 1000.0;
    text.split([' ', '\n', '\u{00A0}', '\t'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut g = Vec::new();
            for c in w.chars() {
                glyphs(c, font, &mut g);
            }
            Word { glyphs: g, size, space: sp }
        })
        .filter(|w| !w.glyphs.is_empty())
        .collect()
}

/// Lines of words that fit `width`; a word longer than a line is broken where it must be.
fn break_lines(ws: Vec<Word>, width: f64) -> Vec<Vec<Word>> {
    let mut lines: Vec<Vec<Word>> = Vec::new();
    let mut cur: Vec<Word> = Vec::new();
    let mut w_cur = 0.0;
    for w in ws {
        let ww = w.width();
        let need = if cur.is_empty() { ww } else { w_cur + w.space + ww };
        if need <= width || cur.is_empty() && ww <= width {
            w_cur = need;
            cur.push(w);
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        if ww <= width {
            w_cur = ww;
            cur.push(w);
            continue;
        }
        // too long for any line (a URL): in pieces
        let mut piece = Word { glyphs: Vec::new(), size: w.size, space: w.space };
        for g in w.glyphs {
            if piece.width() + g.2 as f64 * w.size / 1000.0 > width && !piece.glyphs.is_empty() {
                lines.push(vec![std::mem::replace(&mut piece, Word { glyphs: Vec::new(), size: w.size, space: w.space })]);
            }
            piece.glyphs.push(g);
        }
        w_cur = piece.width();
        cur.push(piece);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

struct Laid {
    st: Style,
    lines: Vec<Vec<Word>>,
}

struct PageOut {
    ops: String,
}

fn esc_bytes(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() + 2);
    s.push('(');
    for &c in b {
        match c {
            b'(' | b')' | b'\\' => {
                s.push('\\');
                s.push(c as char);
            }
            32..=126 => s.push(c as char),
            _ => s += &format!("\\{c:03o}"),
        }
    }
    s.push(')');
    s
}

/// Draws a line of words at (x, y) (baseline).
fn draw_line(ops: &mut String, words: &[Word], x: f64, y: f64, grey: f64) {
    let mut cx = x;
    ops.push_str(&format!("{grey:.3} g\n"));
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            cx += w.space;
        }
        let mut k = 0;
        while k < w.glyphs.len() {
            let f = w.glyphs[k].0;
            let mut j = k;
            let mut bytes = Vec::new();
            let mut adv = 0.0;
            while j < w.glyphs.len() && w.glyphs[j].0 == f {
                bytes.push(w.glyphs[j].1);
                adv += w.glyphs[j].2 as f64 * w.size / 1000.0;
                j += 1;
            }
            ops.push_str(&format!("BT /F{} {:.2} Tf 1 0 0 1 {cx:.2} {y:.2} Tm {} Tj ET\n", f.id(), w.size, esc_bytes(&bytes)));
            cx += adv;
            k = j;
        }
    }
}

/// The PDF of these blocks.
pub(super) fn render(blocks: &[Block], title: &str, letter: bool) -> Vec<u8> {
    let (pw, ph): (f64, f64) = if letter { (612.0, 792.0) } else { (595.28, 841.89) };
    let (ml, mr, mt, mb): (f64, f64, f64, f64) = (70.0, 70.0, 68.0, 72.0);
    let width = pw - ml - mr;

    let title_st = style(Font::HelvBold, 17.0, 21.0, 0.0, 0.0, 6.0);
    let byline = style(Font::Helv, 9.5, 13.0, 0.35, 0.0, 0.0);
    let small = Style { indent: 0.0, ..style(Font::HelvOblique, 8.5, 11.5, 0.4, 10.0, 6.0) };
    let heading = Style { keep_with_next: true, rule: true, ..style(Font::HelvBold, 12.5, 16.0, 0.0, 18.0, 8.0) };
    let location = Style { keep_with_next: true, ..style(Font::HelvBold, 9.5, 12.5, 0.1, 12.0, 4.0) };
    let quote = Style { indent: 12.0, bar: true, ..style(Font::Times, 10.5, 14.0, 0.25, 0.0, 6.0) };
    let para = style(Font::Times, 11.0, 15.0, 0.0, 0.0, 6.0);
    let compact = style(Font::Times, 10.5, 14.0, 0.1, 9.0, 3.0);

    let mut laid: Vec<Laid> = Vec::new();
    for b in blocks {
        let (st, ws) = match b {
            Block::Title(t) => (title_st, words(t, title_st.font, title_st.size)),
            Block::Byline(t) => (byline, words(t, byline.font, byline.size)),
            Block::Small(t) => (small, words(t, small.font, small.size)),
            Block::Heading(t) => (heading, words(t, heading.font, heading.size)),
            Block::Location(t) => (location, words(t, location.font, location.size)),
            Block::Quote(t) => (quote, words(&format!("“{t}”"), quote.font, quote.size)),
            Block::Para(t) => (para, words(t, para.font, para.size)),
            Block::Compact(l, q) => {
                let mut ws = if l.is_empty() { Vec::new() } else { words(&format!("{l}:"), Font::HelvBold, 9.5) };
                ws.extend(words(&format!("“{q}”"), Font::TimesItalic, compact.size));
                (compact, ws)
            }
        };
        let lines = break_lines(ws, width - st.indent);
        laid.push(Laid { st, lines });
    }

    // pages
    let mut pages: Vec<PageOut> = vec![PageOut { ops: String::new() }];
    let top = ph - mt;
    let mut y = top; // the top of the next line's box
    for (i, l) in laid.iter().enumerate() {
        let st = l.st;
        let at_top = (y - top).abs() < 0.01;
        let before = if at_top { 0.0 } else { st.before };
        // the block (or its first two lines) and, when it keeps with the next, the next's first two
        let mut need = before + st.leading * (l.lines.len().min(2) as f64);
        if st.keep_with_next {
            need = before + st.leading * l.lines.len() as f64 + st.after;
            if let Some(n) = laid.get(i + 1) {
                need += n.st.before + n.st.leading * (n.lines.len().min(2) as f64);
            }
        }
        if y - need < mb && !at_top {
            pages.push(PageOut { ops: String::new() });
            y = top;
        } else {
            y -= before;
        }
        let mut bar_top = y;
        for line in &l.lines {
            if y - st.leading < mb {
                if st.bar {
                    let p = pages.last_mut().unwrap();
                    p.ops.push_str(&format!("0.78 g {:.2} {:.2} 1.6 {:.2} re f\n", ml + 1.0, y + 2.0, bar_top - y - 2.0));
                }
                pages.push(PageOut { ops: String::new() });
                y = top;
                bar_top = y;
            }
            let base = y - st.leading + (st.leading - st.size) / 2.0 + st.size * 0.22;
            draw_line(&mut pages.last_mut().unwrap().ops, line, ml + st.indent, base, st.grey);
            y -= st.leading;
        }
        if st.bar && !l.lines.is_empty() {
            let p = pages.last_mut().unwrap();
            p.ops.push_str(&format!("0.78 g {:.2} {:.2} 1.6 {:.2} re f\n", ml + 1.0, y + 2.0, bar_top - y - 2.0));
        }
        if st.rule {
            let p = pages.last_mut().unwrap();
            p.ops.push_str(&format!("0.82 G 0.5 w {ml:.2} {:.2} m {:.2} {:.2} l S\n", y - 2.0, pw - mr, y - 2.0));
        }
        y -= st.after;
    }

    // page numbers
    let n = pages.len();
    for (i, p) in pages.iter_mut().enumerate() {
        let ws = words(&format!("{} / {n}", i + 1), Font::Helv, 8.5);
        let w: f64 = ws.iter().map(|w| w.width()).sum::<f64>() + ws.iter().skip(1).map(|w| w.space).sum::<f64>();
        draw_line(&mut p.ops, &ws, (pw - w) / 2.0, mb / 2.0, 0.45);
    }

    // the file
    let mut objs: Vec<Vec<u8>> = Vec::new();
    let nf = Font::ALL.len();
    let first_page = 3 + nf + 1; // catalog, pages, fonts, info, then (page, content) pairs
    objs.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", first_page + 2 * i)).collect();
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).into_bytes());
    for f in Font::ALL {
        let enc = if f == Font::Symbol { "" } else { " /Encoding /WinAnsiEncoding" };
        objs.push(format!("<< /Type /Font /Subtype /Type1 /BaseFont /{}{enc} >>", f.base()).into_bytes());
    }
    let mut info_title = Vec::new();
    glyphs_str(title, &mut info_title);
    objs.push(format!("<< /Title {} /Producer (Lunta) >>", esc_bytes(&info_title)).into_bytes());
    let fonts: String = Font::ALL.iter().map(|f| format!("/F{} {} 0 R", f.id(), 2 + f.id())).collect::<Vec<_>>().join(" ");
    for (i, p) in pages.iter().enumerate() {
        objs.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] /Resources << /Font << {fonts} >> >> /Contents {} 0 R >>",
                first_page + 2 * i + 1
            )
            .into_bytes(),
        );
        let mut s = format!("<< /Length {} >>\nstream\n", p.ops.len()).into_bytes();
        s.extend_from_slice(p.ops.as_bytes());
        s.extend_from_slice(b"\nendstream");
        objs.push(s);
    }
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R /Info {} 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1, 3 + nf).as_bytes(),
    );
    out
}

/// A title for the document info, in WinAnsi.
fn glyphs_str(s: &str, out: &mut Vec<u8>) {
    let mut g = Vec::new();
    for c in s.chars() {
        glyphs(c, Font::Helv, &mut g);
    }
    out.extend(g.into_iter().filter(|g| g.0 != Font::Symbol).map(|g| g.1));
}
