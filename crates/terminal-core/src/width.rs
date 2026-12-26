// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! Character width classification for wide/CJK/grapheme handling (task 5,
//! MEM-1 bounded cell model). No external dependencies: a compact table of
//! East Asian Wide/Fullwidth ranges plus combining/zero-width ranges.

/// Marker stored in the `ch` field of a wide character's continuation cell.
/// Formatters and the renderer skip it; `Terminal::cell` still exposes it so
/// erase/resize logic can find the pair.
pub const CONTINUATION: char = '\u{0}';

/// Maximum combining marks stored per cell.
pub const MAX_COMBINING_PER_CELL: usize = 4;

/// Whether `ch` is a zero-width combining/format character.
pub fn is_combining(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05BD
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06DC
            | 0x0711
            | 0x0730..=0x074A
            | 0x07A6..=0x07B0
            | 0x0901..=0x0903
            | 0x093A..=0x094F
            | 0x0951..=0x0957
            | 0x0962..=0x0963
            | 0x0981..=0x0983
            | 0x09BC..=0x09C4
            | 0x09D7
            | 0x0A01..=0x0A03
            | 0x0A3C..=0x0A51
            | 0x0A70..=0x0A71
            | 0x0A81..=0x0A83
            | 0x0ABC..=0x0AC5
            | 0x0B01..=0x0B03
            | 0x0B3C..=0x0B57
            | 0x0B82
            | 0x0BBE..=0x0BD7
            | 0x0C00..=0x0C04
            | 0x0C3E..=0x0C56
            | 0x0C81..=0x0C83
            | 0x0CBC..=0x0CD6
            | 0x0D01..=0x0D03
            | 0x0D3E..=0x0D57
            | 0x0D82..=0x0D83
            | 0x0DCA..=0x0DDF
            | 0x0E31
            | 0x0E34..=0x0E3A
            | 0x0E47..=0x0E4E
            | 0x0EB1
            | 0x0EB4..=0x0EBC
            | 0x0EC8..=0x0ECE
            | 0x0F18..=0x0F19
            | 0x0F35
            | 0x0F37
            | 0x0F39
            | 0x0F71..=0x0F7E
            | 0x0F80..=0x0F84
            | 0x0F86..=0x0F87
            | 0x0F8D..=0x0FBC
            | 0x0FC6
            | 0x102D..=0x103E
            | 0x1058..=0x105E
            | 0x1071..=0x1074
            | 0x1082..=0x108D
            | 0x109D
            | 0x135D..=0x135F
            | 0x1712..=0x1714
            | 0x1732..=0x1734
            | 0x1752..=0x1753
            | 0x1772..=0x1773
            | 0x17B4..=0x17D3
            | 0x180B..=0x180D
            | 0x18A9
            | 0x1920..=0x1932
            | 0x1939..=0x193B
            | 0x1A17..=0x1A1B
            | 0x1AB0..=0x1AFF
            | 0x1B00..=0x1B04
            | 0x1B34..=0x1B44
            | 0x1B6B..=0x1B73
            | 0x1B80..=0x1B82
            | 0x1BA1..=0x1BAD
            | 0x1BE6..=0x1BF3
            | 0x1C24..=0x1C37
            | 0x1CD0..=0x1CD2
            | 0x1CD4..=0x1CE8
            | 0x1CED
            | 0x1CF2..=0x1CF4
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0x20D0..=0x20F0
            | 0x2CEF..=0x2CF1
            | 0x2D7F..=0x2D7F
            | 0x2DE0..=0x2DFF
            | 0x302A..=0x302F
            | 0x3099..=0x309A
            | 0xA66F..=0xA672
            | 0xA674..=0xA67D
            | 0xA69E..=0xA69F
            | 0xA6F0..=0xA6F1
            | 0xA802
            | 0xA806
            | 0xA80B
            | 0xA823..=0xA827
            | 0xA880..=0xA881
            | 0xA8B4..=0xA8C4
            | 0xA8E0..=0xA8F1
            | 0xA926..=0xA92D
            | 0xA947..=0xA953
            | 0xA980..=0xA983
            | 0xA9B3..=0xA9C0
            | 0xA9E5
            | 0xAA29..=0xAA36
            | 0xAA43
            | 0xAA4C..=0xAA4D
            | 0xAAB0
            | 0xAAB2..=0xAAB4
            | 0xAAB7..=0xAAB8
            | 0xAABE..=0xAABF
            | 0xAAC1
            | 0xAAEB..=0xAAEF
            | 0xAAF5..=0xAAF6
            | 0xABE3..=0xABEA
            | 0xABEC..=0xABED
            | 0xFB1E
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xFEFF
            | 0x1D167..=0x1D169
            | 0x1D173..=0x1D182
            | 0x1D185..=0x1D18B
            | 0x1D1AA..=0x1D1AD
            | 0x1D242..=0x1D244
            | 0xE0100..=0xE01EF
    )
}

/// Whether `ch` is East Asian Wide or Fullwidth (occupies two cells).
pub fn is_wide(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xA960..=0xA97F
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1B000..=0x1B001
            | 0x1F004
            | 0x1F0CF
            | 0x1F18E
            | 0x1F191..=0x1F19A
            | 0x1F200..=0x1F202
            | 0x1F210..=0x1F23B
            | 0x1F240..=0x1F248
            | 0x1F250..=0x1F251
            | 0x1F300..=0x1F64F
            | 0x1F680..=0x1F6FF
            | 0x1F900..=0x1F9FF
            | 0x1FA70..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

/// Display width of `ch` in cells: 0 for combining/zero-width, 2 for wide,
/// 1 otherwise. Control characters are treated as width 1 (they are never
/// printed by the parser).
pub fn char_width(ch: char) -> usize {
    if is_combining(ch) {
        0
    } else if is_wide(ch) {
        2
    } else {
        1
    }
}
