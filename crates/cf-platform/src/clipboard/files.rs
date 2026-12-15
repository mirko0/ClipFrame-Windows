//! Putting files on the clipboard as a file drop (`CF_HDROP`), the format Explorer and chat
//! apps paste as attachments.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows::Win32::System::DataExchange::{EmptyClipboard, RegisterClipboardFormatW};
use windows::Win32::System::Ole::{CF_HDROP, DROPEFFECT_COPY};
use windows::core::w;

use super::{ClipboardError, OpenClipboardGuard, OwnerWindow, set_data};

/// Size of `DROPFILES`: `pFiles`, `pt.x`, `pt.y`, `fNC`, `fWide`, four bytes each.
const DROPFILES_SIZE: u32 = 20;

/// Puts `paths` on the clipboard as a file drop (`CF_HDROP` with a wide `DROPFILES` list),
/// plus `Preferred DropEffect` = `DROPEFFECT_COPY`, so Explorer and chat apps paste the
/// files. An empty list leaves the clipboard untouched.
///
/// Safe to call from a worker thread: it creates its own hidden owner window.
///
/// # Errors
/// [`ClipboardError`] when the clipboard stays busy or a Win32 call fails.
pub fn set_files(paths: &[PathBuf]) -> Result<(), ClipboardError> {
    if paths.is_empty() {
        return Ok(());
    }
    let wide: Vec<Vec<u16>> = paths
        .iter()
        .map(|path| path.as_os_str().encode_wide().collect())
        .collect();
    let owner = OwnerWindow::create()?;
    let _open = OpenClipboardGuard::open(owner.0)?;
    // SAFETY: the clipboard is open and owned by `owner`.
    unsafe { EmptyClipboard() }.map_err(|_| ClipboardError::Win32("EmptyClipboard"))?;
    set_data(u32::from(CF_HDROP.0), &drop_files_bytes(&wide))?;
    // SAFETY: the argument is a valid null-terminated wide string literal.
    let effect_format = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) };
    if effect_format != 0 {
        set_data(effect_format, &DROPEFFECT_COPY.0.to_le_bytes())?;
    }
    Ok(())
}

/// The `CF_HDROP` payload: a `DROPFILES` header (wide names, no drop point) followed by
/// each path as NUL-terminated UTF-16, the list ending with an extra NUL.
pub(crate) fn drop_files_bytes(paths: &[Vec<u16>]) -> Vec<u8> {
    let chars: usize = paths.iter().map(|p| p.len() + 1).sum::<usize>() + 1;
    let mut out = Vec::with_capacity(DROPFILES_SIZE as usize + chars * 2);
    out.extend_from_slice(&DROPFILES_SIZE.to_le_bytes()); // pFiles: list follows the header
    out.extend_from_slice(&[0; 12]); // pt.x, pt.y, fNC
    out.extend_from_slice(&1_u32.to_le_bytes()); // fWide
    for path in paths {
        for unit in path.iter().chain(std::iter::once(&0)) {
            out.extend_from_slice(&unit.to_le_bytes());
        }
    }
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn read_u32(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn header_points_past_itself_and_marks_wide_names() {
        let bytes = drop_files_bytes(&[utf16("a")]);
        assert_eq!(read_u32(&bytes, 0), 20);
        assert_eq!(read_u32(&bytes, 4), 0);
        assert_eq!(read_u32(&bytes, 8), 0);
        assert_eq!(read_u32(&bytes, 12), 0);
        assert_eq!(read_u32(&bytes, 16), 1);
    }

    #[test]
    fn paths_are_nul_separated_and_the_list_double_nul_terminated() {
        let bytes = drop_files_bytes(&[utf16(r"C:\a.mp4"), utf16(r"D:\é.png")]);
        let list: Vec<u16> = bytes[20..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        let expected: Vec<u16> =
            [utf16(r"C:\a.mp4"), vec![0], utf16(r"D:\é.png"), vec![0, 0]].concat();
        assert_eq!(list, expected);
        assert_eq!(bytes.len() % 2, 0);
    }
}
