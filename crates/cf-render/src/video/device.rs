//! The recorder's Direct3D 11 device: video-capable, thread-safe and shared with Media
//! Foundation (for hardware encoding) and Windows.Graphics.Capture (for frames).

use std::sync::OnceLock;

use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::{E_POINTER, HMODULE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Media::MediaFoundation::{
    IMFDXGIDeviceManager, MFCreateDXGIDeviceManager, MFSTARTUP_FULL, MFStartup,
};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows::core::Interface as _;

use crate::GpuError;

/// `MF_VERSION` from `mfapi.h` (`MF_SDK_VERSION << 16 | MF_API_VERSION`).
const MF_VERSION: u32 = 0x0002_0070;

/// A Direct3D 11 device for recording. Every object made from it may be used from any
/// thread: the device is multithread-protected and the process stays in the MTA.
#[derive(Debug, Clone)]
pub struct VideoDevice {
    pub(crate) d3d: ID3D11Device,
    pub(crate) context: ID3D11DeviceContext,
    pub(crate) manager: IMFDXGIDeviceManager,
    pub(crate) winrt: IDirect3DDevice,
    /// Whether this is a real GPU (false: WARP, so hardware encoding is pointless).
    pub hardware: bool,
}

// SAFETY: the device is created multithread-protected (ID3D11Multithread), the DXGI device
// manager and the WinRT device wrapper are free-threaded, and the process-wide MTA is kept
// alive by `start_media`, so these interfaces may be used from any thread.
unsafe impl Send for VideoDevice {}
// SAFETY: as above.
unsafe impl Sync for VideoDevice {}

impl VideoDevice {
    /// Creates the device on the hardware adapter, falling back to WARP.
    ///
    /// # Errors
    /// [`GpuError`] when Direct3D, Media Foundation or the WinRT wrapper can't be set up.
    pub fn new() -> Result<Self, GpuError> {
        start_media()?;
        let (d3d, hardware) = match create(D3D_DRIVER_TYPE_HARDWARE) {
            Ok(device) => (device, true),
            Err(err) => {
                tracing::warn!(
                    "hardware Direct3D 11 unavailable for recording ({err}); using WARP"
                );
                (create(D3D_DRIVER_TYPE_WARP)?, false)
            }
        };
        let multithread: ID3D11Multithread = d3d.cast()?;
        // SAFETY: plain setter on a valid device, before it is shared with other threads.
        let _ = unsafe { multithread.SetMultithreadProtected(true) };
        // SAFETY: plain getter on a valid device.
        let context = unsafe { d3d.GetImmediateContext()? };
        let mut token = 0;
        let mut manager = None;
        // SAFETY: both out-pointers are valid for the call.
        unsafe { MFCreateDXGIDeviceManager(&raw mut token, &raw mut manager)? };
        let manager = manager.ok_or_else(|| windows::core::Error::from(E_POINTER))?;
        // SAFETY: `token` came from the call above; the device is valid.
        unsafe { manager.ResetDevice(&d3d, token)? };
        let dxgi: IDXGIDevice = d3d.cast()?;
        // SAFETY: `dxgi` is the DXGI side of a valid D3D11 device.
        let winrt: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        Ok(Self {
            d3d,
            context,
            manager,
            winrt,
            hardware,
        })
    }
}

/// Starts Media Foundation and keeps the process in the multithreaded apartment (once).
pub(crate) fn start_media() -> Result<(), GpuError> {
    static STARTED: OnceLock<Result<(), windows::core::HRESULT>> = OnceLock::new();
    STARTED
        .get_or_init(|| {
            // SAFETY: no preconditions; the cookie is never released, so the MTA lives as
            // long as the process (see cf-platform's `com` module for why).
            unsafe { CoIncrementMTAUsage() }.map_err(|e| e.code())?;
            // SAFETY: no preconditions; Media Foundation stays started until exit.
            unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map_err(|e| e.code())
        })
        .map_err(|code| GpuError(code.into()))
}

fn create(driver: D3D_DRIVER_TYPE) -> windows::core::Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: `device` is a valid out-pointer; defaults for everything else. Video support
    // lets Media Foundation convert and encode on this device.
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            None,
        )?;
    }
    device.ok_or_else(|| E_POINTER.into())
}
