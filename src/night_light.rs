//! Night Light has no public API. Windows keeps its state in a binary registry
//! value, and changing that value switches it. The layout was worked out by the
//! nightlight-cli project by Nathan Babcock.

pub fn is_enabled(data: &[u8]) -> bool {
    data.get(18) == Some(&0x15)
}

pub fn toggled(data: &[u8]) -> Option<Vec<u8>> {
    let mut new = if is_enabled(data) {
        if data.len() < 43 {
            return None;
        }
        let mut new = vec![0u8; 41];
        new[..22].copy_from_slice(&data[..22]);
        new[23..41].copy_from_slice(&data[25..43]);
        new[18] = 0x13;
        new
    } else {
        if data.len() < 41 {
            return None;
        }
        let mut new = vec![0u8; 43];
        new[..22].copy_from_slice(&data[..22]);
        new[25..43].copy_from_slice(&data[23..41]);
        new[18] = 0x15;
        new[23] = 0x10;
        new[24] = 0x00;
        new
    };
    // A counter that tells Windows the value changed.
    if let Some(byte) = new[10..15].iter_mut().find(|byte| **byte != 0xFF) {
        *byte += 1;
    }
    Some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(length: usize, marker: u8) -> Vec<u8> {
        let mut data: Vec<u8> = (100..100 + length as u8).collect();
        data[18] = marker;
        data
    }

    #[test]
    fn turns_off() {
        let on = state(43, 0x15);
        let off = toggled(&on).unwrap();
        assert!(is_enabled(&on));
        assert!(!is_enabled(&off));
        assert_eq!(off.len(), 41);
        assert_eq!(off[..10], on[..10]);
        assert_eq!(off[10], on[10] + 1);
        assert_eq!(off[11..18], on[11..18]);
        assert_eq!(off[18], 0x13);
        assert_eq!(off[19..22], on[19..22]);
        assert_eq!(off[22], 0);
        assert_eq!(off[23..], on[25..43]);
    }

    #[test]
    fn turns_on() {
        let off = state(41, 0x13);
        let on = toggled(&off).unwrap();
        assert!(is_enabled(&on));
        assert_eq!(on.len(), 43);
        assert_eq!(on[10], off[10] + 1);
        assert_eq!(on[19..22], off[19..22]);
        assert_eq!(on[22..25], [0, 0x10, 0x00]);
        assert_eq!(on[25..], off[23..41]);
    }

    #[test]
    fn the_counter_skips_full_bytes() {
        let mut data = state(41, 0x13);
        data[10] = 0xFF;
        data[11] = 0xFF;
        data[12] = 7;
        assert_eq!(toggled(&data).unwrap()[10..15], [0xFF, 0xFF, 8, data[13], data[14]]);
    }

    #[test]
    fn leaves_unknown_data_alone() {
        assert_eq!(toggled(&[]), None);
        assert_eq!(toggled(&state(42, 0x15)), None);
        assert_eq!(toggled(&state(40, 0x13)), None);
    }
}
