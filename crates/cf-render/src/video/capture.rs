//! Screen frames from Windows.Graphics.Capture, as GPU textures on the recorder's device.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{IInspectable, Interface as _};

use super::VideoDevice;
use crate::GpuError;

/// Frames the pool holds; two lets one be encoded while the next arrives.
const POOL_FRAMES: i32 = 2;

/// What to record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSource {
    /// A whole monitor (`HMONITOR` value).
    Monitor(isize),
    /// One window (`HWND` value); follows it as it moves.
    Window(isize),
}

#[derive(Debug, Default)]
struct Signal {
    ready: Mutex<bool>,
    changed: Condvar,
}

/// A running capture session. Frames are taken with [`ScreenCapture::next_frame`].
#[derive(Debug)]
pub struct ScreenCapture {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    device: VideoDevice,
    signal: Arc<Signal>,
    token: i64,
    size: SizeInt32,
}

/// One captured frame. The texture stays valid while this value lives.
#[derive(Debug)]
pub struct CapturedFrame {
    _frame: Direct3D11CaptureFrame,
    pub(crate) texture: ID3D11Texture2D,
    /// When it was composed, in 100 ns units of the `QueryPerformanceCounter` clock.
    pub time: i64,
    /// Its size in pixels.
    pub size: (u32, u32),
}

impl ScreenCapture {
    /// Starts capturing `source`. `cursor` draws the mouse pointer into the frames.
    ///
    /// # Errors
    /// [`GpuError`] when capture isn't supported or the source is gone.
    pub fn start(
        device: &VideoDevice,
        source: CaptureSource,
        cursor: bool,
    ) -> Result<Self, GpuError> {
        let item = create_item(source)?;
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &device.winrt,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            POOL_FRAMES,
            size,
        )?;
        let signal = Arc::new(Signal::default());
        let notify = Arc::clone(&signal);
        let token = pool.FrameArrived(&TypedEventHandler::<
            Direct3D11CaptureFramePool,
            IInspectable,
        >::new(move |_, _| {
            *notify.ready.lock().unwrap_or_else(PoisonError::into_inner) = true;
            notify.changed.notify_one();
            Ok(())
        }))?;
        let session = pool.CreateCaptureSession(&item)?;
        session.SetIsCursorCaptureEnabled(cursor)?;
        // Windows 11 only (and later Windows 10 builds); the yellow border stays elsewhere.
        if let Err(err) = session.SetIsBorderRequired(false) {
            tracing::debug!("capture border stays: {err}");
        }
        session.StartCapture()?;
        tracing::info!(
            ?source,
            width = size.Width,
            height = size.Height,
            "screen capture started"
        );
        Ok(Self {
            pool,
            session,
            device: device.clone(),
            signal,
            token,
            size,
        })
    }

    /// The source's current size in pixels.
    pub fn size(&self) -> (u32, u32) {
        (dim(self.size.Width), dim(self.size.Height))
    }

    /// Waits up to `timeout` for a new frame and returns the newest one (older frames that
    /// queued up meanwhile are skipped). `None` when nothing changed on screen.
    ///
    /// # Errors
    /// [`GpuError`] when the session failed (e.g. the window closed).
    pub fn next_frame(&mut self, timeout: Duration) -> Result<Option<CapturedFrame>, GpuError> {
        {
            let ready = self
                .signal
                .ready
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let (mut ready, _) = self
                .signal
                .changed
                .wait_timeout_while(ready, timeout, |ready| !*ready)
                .unwrap_or_else(PoisonError::into_inner);
            *ready = false;
        }
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        let Some(frame) = newest else { return Ok(None) };
        let content = frame.ContentSize()?;
        if content != self.size {
            // Resolution or window size changed: future frames come at the new size.
            self.size = content;
            self.pool.Recreate(
                &self.device.winrt,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                POOL_FRAMES,
                content,
            )?;
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: the surface wraps a D3D11 texture of the recorder's device.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
        let TimeSpan { Duration: time } = frame.SystemRelativeTime()?;
        Ok(Some(CapturedFrame {
            _frame: frame,
            texture,
            time,
            size: (dim(content.Width), dim(content.Height)),
        }))
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// Whether this Windows version can record the screen.
pub fn capture_supported() -> bool {
    GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

fn create_item(source: CaptureSource) -> Result<GraphicsCaptureItem, GpuError> {
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    // SAFETY: the handles come from the caller as plain values; an invalid one makes the
    // call fail with an error instead of touching memory.
    let item = unsafe {
        match source {
            CaptureSource::Monitor(handle) => {
                interop.CreateForMonitor(HMONITOR(handle as *mut _))?
            }
            CaptureSource::Window(handle) => interop.CreateForWindow(HWND(handle as *mut _))?,
        }
    };
    Ok(item)
}

fn dim(value: i32) -> u32 {
    u32::try_from(value).unwrap_or(0)
}
