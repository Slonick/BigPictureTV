//! Reads the display modes a monitor announces in its EDID block. Windows only
//! lists a short set of modes for displays that are turned off, and a TV is
//! usually off when the user sets up game mode.

/// Width, height and refresh rate in Hz.
pub type Mode = (u32, u32, u32);

const HEADER: [u8; 8] = [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
const NAME_DESCRIPTOR: u8 = 0xFC;

/// CTA-861 video identification codes, up to 8K.
const VIC_TABLE: &[(u8, u32, u32, u32)] = &[
    (1, 640, 480, 60), (2, 720, 480, 60), (3, 720, 480, 60), (4, 1280, 720, 60),
    (16, 1920, 1080, 60), (17, 720, 576, 50), (18, 720, 576, 50), (19, 1280, 720, 50),
    (31, 1920, 1080, 50), (32, 1920, 1080, 24), (33, 1920, 1080, 25), (34, 1920, 1080, 30),
    (60, 1280, 720, 24), (61, 1280, 720, 25), (62, 1280, 720, 30), (63, 1920, 1080, 120),
    (64, 1920, 1080, 100), (65, 1280, 720, 100), (66, 1280, 720, 120),
    (93, 3840, 2160, 24), (94, 3840, 2160, 25), (95, 3840, 2160, 30), (96, 3840, 2160, 50),
    (97, 3840, 2160, 60), (98, 4096, 2160, 24), (99, 4096, 2160, 25), (100, 4096, 2160, 30),
    (101, 4096, 2160, 50), (102, 4096, 2160, 60), (103, 3840, 2160, 100),
    (104, 3840, 2160, 120), (117, 3840, 2160, 100), (118, 3840, 2160, 120),
    (119, 3840, 2160, 100), (120, 3840, 2160, 120), (193, 5120, 2160, 100),
    (194, 5120, 2160, 120), (195, 7680, 4320, 24), (196, 7680, 4320, 25),
    (197, 7680, 4320, 30), (198, 7680, 4320, 48), (199, 7680, 4320, 50),
    (200, 7680, 4320, 60), (201, 7680, 4320, 100), (202, 7680, 4320, 120),
];

const ESTABLISHED_1: &[(u8, Mode)] = &[
    (0x80, (720, 400, 70)), (0x40, (720, 400, 88)), (0x20, (640, 480, 60)),
    (0x10, (640, 480, 67)), (0x08, (640, 480, 72)), (0x04, (640, 480, 75)),
    (0x02, (800, 600, 56)), (0x01, (800, 600, 60)),
];

const ESTABLISHED_2: &[(u8, Mode)] = &[
    (0x80, (800, 600, 72)), (0x40, (800, 600, 75)), (0x20, (832, 624, 75)),
    (0x08, (1024, 768, 60)), (0x04, (1024, 768, 70)), (0x02, (1024, 768, 75)),
    (0x01, (1280, 1024, 75)),
];

fn detailed_timing(d: &[u8]) -> Option<Mode> {
    let pixel_clock = u64::from(d[0]) | (u64::from(d[1]) << 8);
    if pixel_clock == 0 || d[17] & 0x80 != 0 {
        return None; // a text descriptor, or an interlaced mode
    }
    let h_active = u32::from(d[2]) | (u32::from(d[4] & 0xF0) << 4);
    let h_blank = u32::from(d[3]) | (u32::from(d[4] & 0x0F) << 8);
    let v_active = u32::from(d[5]) | (u32::from(d[7] & 0xF0) << 4);
    let v_blank = u32::from(d[6]) | (u32::from(d[7] & 0x0F) << 8);
    let total = u64::from(h_active + h_blank) * u64::from(v_active + v_blank);
    if total == 0 {
        return None;
    }
    let refresh = (pixel_clock * 10_000 + total / 2) / total;
    Some((h_active, v_active, refresh as u32))
}

pub fn modes(edid: &[u8]) -> Vec<Mode> {
    let mut modes = Vec::new();
    if edid.len() < 128 || edid[..8] != HEADER {
        return modes;
    }

    for &(mask, mode) in ESTABLISHED_1 {
        if edid[35] & mask != 0 {
            modes.push(mode);
        }
    }
    for &(mask, mode) in ESTABLISHED_2 {
        if edid[36] & mask != 0 {
            modes.push(mode);
        }
    }
    for i in 0..4 {
        modes.extend(detailed_timing(&edid[54 + i * 18..72 + i * 18]));
    }

    let extensions = usize::from(edid[126]);
    for block in edid.as_chunks::<128>().0.iter().skip(1).take(extensions) {
        if block[0] != 0x02 {
            continue; // not a CTA-861 extension
        }
        let dtd_start = usize::from(block[2]);
        if dtd_start == 0 {
            continue;
        }

        let mut index = 4;
        while index < dtd_start.min(128) {
            let tag = block[index] >> 5;
            let length = usize::from(block[index] & 0x1F);
            if tag == 2 {
                for &byte in block.iter().skip(index + 1).take(length) {
                    // Codes 1-64 use the top bit as a "native" flag.
                    let vic = if byte & 0x7F <= 64 { byte & 0x7F } else { byte };
                    modes.extend(
                        VIC_TABLE.iter().find(|entry| entry.0 == vic).map(|e| (e.1, e.2, e.3)),
                    );
                }
            }
            index += length + 1;
        }

        let mut index = dtd_start;
        while index + 18 <= 128 && !(block[index] == 0 && block[index + 1] == 0) {
            modes.extend(detailed_timing(&block[index..index + 18]));
            index += 18;
        }
    }

    modes
}

/// The name the display gives itself, empty when it has none.
pub fn name(edid: &[u8]) -> String {
    if edid.len() < 128 || edid[..8] != HEADER {
        return String::new();
    }
    let descriptors = (0..4).map(|index| &edid[54 + index * 18..72 + index * 18]);
    let is_name = |descriptor: &&[u8]| descriptor[..4] == [0, 0, 0, NAME_DESCRIPTOR];
    let letters = descriptors.filter(is_name).flat_map(|descriptor| &descriptor[5..]);
    let name: String = letters.map(|letter| char::from(*letter)).take_while(|letter| (' '..='~').contains(letter)).collect();
    name.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_block() -> Vec<u8> {
        let mut edid = vec![0u8; 128];
        edid[..8].copy_from_slice(&[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
        edid
    }

    fn timing_1080p60() -> [u8; 18] {
        let mut d = [0u8; 18];
        d[0] = (14850u16 & 0xFF) as u8;
        d[1] = (14850u16 >> 8) as u8;
        d[2] = (1920 & 0xFF) as u8;
        d[3] = (280 & 0xFF) as u8;
        d[4] = (((1920 >> 8) << 4) | (280 >> 8)) as u8;
        d[5] = (1080 & 0xFF) as u8;
        d[6] = 45;
        d[7] = ((1080 >> 8) << 4) as u8;
        d
    }

    #[test]
    fn rejects_garbage() {
        assert!(modes(&[]).is_empty());
        assert!(modes(&[1u8; 128]).is_empty());
    }

    #[test]
    fn reads_established_and_detailed_timings() {
        let mut edid = base_block();
        edid[35] = 0x20 | 0x01;
        edid[36] = 0x08;
        edid[54..72].copy_from_slice(&timing_1080p60());
        let found = modes(&edid);
        assert_eq!(found, vec![(640, 480, 60), (800, 600, 60), (1024, 768, 60), (1920, 1080, 60)]);
    }

    #[test]
    fn reads_cta_extension() {
        let mut edid = base_block();
        edid[126] = 1;
        let mut ext = vec![0u8; 128];
        ext[0] = 0x02;
        ext[2] = 4 + 4; // three video codes after the block header
        ext[4] = (2 << 5) | 3;
        ext[5] = 16 | 0x80; // 1080p60, flagged native
        ext[6] = 97; // 2160p60
        ext[7] = 118; // 2160p120
        ext[8..26].copy_from_slice(&timing_1080p60());
        edid.extend(ext);
        let found = modes(&edid);
        assert_eq!(
            found,
            vec![(1920, 1080, 60), (3840, 2160, 60), (3840, 2160, 120), (1920, 1080, 60)]
        );
    }

    #[test]
    fn reads_every_timing_of_an_extension() {
        let mut edid = base_block();
        edid[126] = 1;
        let mut ext = [0u8; 128];
        ext[0] = 0x02;
        ext[2] = 4;
        let mut timing = timing_1080p60();
        timing[0] = 0;
        ext[4..22].copy_from_slice(&timing);
        timing[1] /= 2;
        ext[22..40].copy_from_slice(&timing);
        edid.extend(ext);
        assert_eq!(modes(&edid), [(1920, 1080, 60), (1920, 1080, 30)]);
    }

    #[test]
    fn counts_long_blanking() {
        let mut timing = timing_1080p60();
        timing[7] |= 1; // 256 more blank lines
        assert_eq!(detailed_timing(&timing), Some((1920, 1080, 49)));
    }

    #[test]
    fn finds_the_video_block_between_others() {
        let mut edid = base_block();
        edid[126] = 1;
        let mut ext = [0u8; 128];
        ext[0] = 0x02;
        ext[2] = 8;
        ext[4..8].copy_from_slice(&[(1 << 5) | 1, 0x23, (2 << 5) | 1, 97]);
        let mut timing = timing_1080p60();
        // Looks like a video block with 1080p60, but the timings start here.
        timing[..2].copy_from_slice(&[(2 << 5) | 1, 16]);
        ext[8..26].copy_from_slice(&timing);
        edid.extend(ext);
        assert_eq!(modes(&edid), [(3840, 2160, 60), (1920, 1080, 17)]);
    }

    #[test]
    fn stops_at_the_end_of_a_full_extension() {
        let mut edid = base_block();
        edid[126] = 1;
        let mut ext = [1u8; 128];
        ext[0] = 0x02;
        ext[2] = 4;
        let mut timing = timing_1080p60();
        timing[..2].copy_from_slice(&[0xFF, 0]);
        for slot in ext[4..112].as_chunks_mut::<18>().0 {
            slot.copy_from_slice(&timing);
        }
        edid.extend(ext);
        assert_eq!(modes(&edid), [(1920, 1080, 1); 6]);
    }

    #[test]
    fn reads_the_name() {
        let mut edid = base_block();
        edid[54..72].copy_from_slice(&timing_1080p60());
        assert_eq!(name(&edid), "");
        edid[72..90].copy_from_slice(b"\0\0\0\xFC\0LG TV SSCR2\n ");
        assert_eq!(name(&edid), "LG TV SSCR2");
        edid[0] = 1;
        assert_eq!(name(&edid), "");
        assert_eq!(name(&[]), "");
    }

    #[test]
    fn ignores_interlaced_and_truncated() {
        let mut edid = base_block();
        let mut timing = timing_1080p60();
        timing[17] = 0x80;
        edid[54..72].copy_from_slice(&timing);
        edid[126] = 3; // claims extensions that are not there
        assert!(modes(&edid).is_empty());
    }
}
