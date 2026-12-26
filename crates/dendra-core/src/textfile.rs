pub fn decode(bytes: &[u8]) -> Option<String> {
    let text = match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok()?.to_string(),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes)?,
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes)?,
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => cp949(bytes)?,
        },
    };
    (!text.contains('\0')).then_some(text)
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let units: Vec<u16> = pairs.iter().map(|b| unit(*b)).collect();
    String::from_utf16(&units).ok()
}

#[cfg(windows)]
fn cp949(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MB_ERR_INVALID_CHARS, MultiByteToWideChar};
    let len = i32::try_from(bytes.len()).ok()?;
    let need = unsafe {
        MultiByteToWideChar(
            949,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            len,
            std::ptr::null_mut(),
            0,
        )
    };
    if need <= 0 {
        return None;
    }
    let mut out = vec![0u16; need as usize];
    let got = unsafe {
        MultiByteToWideChar(
            949,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            len,
            out.as_mut_ptr(),
            need,
        )
    };
    (got == need)
        .then(|| String::from_utf16(&out).ok())
        .flatten()
}

#[cfg(not(windows))]
fn cp949(_: &[u8]) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn 엑셀이_저장한_꼴을_읽는다() {
        assert_eq!(decode("가,1".as_bytes()).unwrap(), "가,1");
        assert_eq!(decode("\u{feff}가,1".as_bytes()).unwrap(), "가,1");
        assert_eq!(decode(&[0xFF, 0xFE, 0x00, 0xAC]).unwrap(), "가");
        #[cfg(windows)]
        assert_eq!(decode(&[0xB0, 0xA1, b',', b'1']).unwrap(), "가,1");
        assert!(decode(&[0x50, 0x4B, 0x03, 0x04, 0x00, 0x00]).is_none());
    }
}
