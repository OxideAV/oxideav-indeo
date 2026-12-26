//! Indeo 3's 4 by 8 cells (mode-byte families C and D) against its 8
//! by 8 cells (E and F): hand-built frames whose luma plane is one cell
//! decode to the same picture, halved horizontally.

/// An Indeo 3 frame of `width` by 16 whose luma plane is one cell,
/// `cell` (its mode byte and codes), and whose chroma planes copy
/// the row above. With `mc`, each plane's leaf takes motion vector
/// 0 from the previous picture first.
fn indeo3_coded_frame(number: u32, flags: u16, width: u16, cell: &[u8], mc: bool) -> Vec<u8> {
    use oxideav_indeo::indeo3::{
        BITSTREAM_HEADER_LEN, FRAME_HEADER_LEN, MAGIC_FRMH, REQUIRED_DEC_VERSION,
    };
    // Tree bits, first bit highest: an MC-tree leaf (1) with a
    // vector (1, then the vector's index byte) or without (0); then
    // a VQ-tree leaf (1) with data (1), or null (0) copying the row
    // above (0 0).
    let (luma_tree, chroma_tree) = if mc {
        (vec![0b1111_0000, 0], vec![0b1110_0000, 0])
    } else {
        (vec![0b1011_0000], vec![0b1010_0000])
    };
    // The vector count, then (vertical, horizontal) per vector.
    let vectors: &[u8] = if mc { &[1, 0, 0, 0, 0, 0] } else { &[0; 4] };
    let mut body = Vec::new();
    let mut offsets = [0u32; 3];
    for (plane, offset) in offsets.iter_mut().enumerate() {
        *offset = (BITSTREAM_HEADER_LEN + body.len()) as u32;
        body.extend_from_slice(vectors);
        if plane == 0 {
            body.extend_from_slice(&luma_tree);
            body.extend_from_slice(cell);
        } else {
            body.extend_from_slice(&chroma_tree);
        }
    }
    let size = (FRAME_HEADER_LEN + BITSTREAM_HEADER_LEN + body.len()) as u32;
    let mut frame = Vec::new();
    frame.extend_from_slice(&number.to_le_bytes());
    frame.extend_from_slice(&0u32.to_le_bytes());
    frame.extend_from_slice(&(number ^ size ^ MAGIC_FRMH).to_le_bytes());
    frame.extend_from_slice(&size.to_le_bytes());
    frame.extend_from_slice(&REQUIRED_DEC_VERSION.to_le_bytes());
    frame.extend_from_slice(&flags.to_le_bytes());
    frame.extend_from_slice(&(size * 8).to_le_bytes());
    // cb_offset 0, a reserved byte and the checksum, then the
    // height and the width.
    frame.extend_from_slice(&[0; 4]);
    frame.extend_from_slice(&16u16.to_le_bytes());
    frame.extend_from_slice(&width.to_le_bytes());
    for offset in offsets {
        frame.extend_from_slice(&offset.to_le_bytes());
    }
    // A reserved word, then alt_quant.
    frame.extend_from_slice(&[0; 20]);
    frame.extend_from_slice(&body);
    frame
}

/// The luma planes of two frames, intra then inter, whose luma is
/// one cell `width` by 16: of `modes[0]` coded `intra`, then of
/// `modes[1]` coded `inter`.
fn indeo3_lumas(width: u16, modes: [u8; 2], intra: &[u8], inter: &[u8]) -> [Vec<u8>; 2] {
    // Periodic intra and intra; then inter, into the other bank.
    const INTRA: u16 = 0x0005;
    const OTHER_BANK: u16 = 0x0200;
    let mut decoder = oxideav_indeo::indeo3::Indeo3PictureDecoder::new();
    let mut luma = |number, flags, mode, codes: &[u8], mc| {
        let cell = [&[mode], codes].concat();
        let frame = indeo3_coded_frame(number, flags, width, &cell, mc);
        decoder.decode(&frame).unwrap().luma
    };
    [
        luma(0, INTRA, modes[0], intra, false),
        luma(1, OTHER_BANK, modes[1], inter, true),
    ]
}

/// Indeo 3's 4 by 8 cells (families C and D) are its 8
/// by 8 cells (E and F) without the horizontal doubling: a cell 16
/// wide of C, then of D, gives the pictures of a cell 32 wide of E,
/// then of F, coded the same, halved. In the C cell, each row pair
/// holds a code's row and its average with the row above. The
/// codes are literals, the escapes that fill a block's rows (FF, FE
/// and FB), and for D, deltas onto the previous picture.
#[test]
fn families_c_and_d_are_e_and_f_without_the_doubling() {
    let intra = [
        0xc4, 0xd8, 0xec, 0xd0, 0xe4, 0xc8, 0xdc, 0xf0, 0xff, 0xe8, 0xcc, 0xd4, 0xfe, 0xe0, 0xfb,
        0x01, 0xd8, 0xec, 0xd0, 0xe4, 0xc8, 0xdc, 0xf0, 0xd4, 0xe8, 0xcc, 0xe0,
    ];
    let inter = [
        0x78, 0x7c, 0x84, 0x8c, 0x90, 0xc4, 0xc8, 0xcc, 0xff, 0xd0, 0xd4, 0xd8, 0xfe, 0xdc, 0xfb,
        0x01, 0xe0, 0xe4, 0xe8, 0xec, 0xf0, 0xf4, 0x78, 0x7c, 0x84, 0x8c, 0x90,
    ];
    // Mode bytes of band 0: 0x30 is C, 0xB0 with a vector D, and
    // 0xA0 E, or F with a vector.
    let narrow = indeo3_lumas(16, [0x30, 0xb0], &intra, &inter);
    let wide = indeo3_lumas(32, [0xa0, 0xa0], &intra, &inter);
    for (n, (narrow, wide)) in narrow.iter().zip(&wide).enumerate() {
        let doubled: Vec<u8> = narrow.iter().flat_map(|&p| [p, p]).collect();
        assert_eq!(&doubled, wide, "frame {n}");
        assert!(narrow.iter().any(|&p| p != narrow[0]), "frame {n} is flat");
    }
    // Rows 2, 4, ... average the rows around them, in the plane's
    // 7 bits (the picture's pixels are those shifted left by one).
    let row = |y: usize| &narrow[0][y * 16..][..16];
    for y in (2..16).step_by(2) {
        for x in 0..16 {
            let (above, below) = (row(y - 1)[x] >> 1, row(y + 1)[x] >> 1);
            assert_eq!(row(y)[x] >> 1, (above + below) >> 1, "row {y}, column {x}");
        }
    }
}
