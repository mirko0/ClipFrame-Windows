//! The standard Windows colour picker.

use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};

thread_local! {
    /// The dialog's 16 "custom colours" slots, kept between uses in this process.
    static CUSTOM: RefCell<[COLORREF; 16]> = const { RefCell::new([COLORREF(0x00FF_FFFF); 16]) };
}

/// Shows the colour picker owned by window `owner` (a raw `HWND` value, 0 for none),
/// starting at `initial` (r, g, b). Returns the chosen colour, or `None` when cancelled.
pub fn choose(owner: isize, initial: (u8, u8, u8)) -> Option<(u8, u8, u8)> {
    CUSTOM.with(|custom| {
        let mut custom = custom.borrow_mut();
        let mut dialog = CHOOSECOLORW {
            lStructSize: u32::try_from(size_of::<CHOOSECOLORW>()).unwrap_or(0),
            hwndOwner: HWND(owner as *mut _),
            rgbResult: COLORREF(rgb(initial)),
            lpCustColors: custom.as_mut_ptr(),
            Flags: CC_FULLOPEN | CC_RGBINIT,
            ..Default::default()
        };
        // SAFETY: `dialog` is fully initialised; `lpCustColors` points to 16 COLORREFs that
        // outlive the modal call.
        let chosen = unsafe { ChooseColorW(&raw mut dialog) }.as_bool();
        chosen.then(|| split(dialog.rgbResult.0))
    })
}

/// A COLORREF value: 0x00BBGGRR.
const fn rgb((r, g, b): (u8, u8, u8)) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const fn split(value: u32) -> (u8, u8, u8) {
    (
        (value & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        ((value >> 16) & 0xFF) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_round_trips() {
        assert_eq!(rgb((0x12, 0x34, 0x56)), 0x0056_3412);
        assert_eq!(split(rgb((1, 2, 3))), (1, 2, 3));
    }
}
