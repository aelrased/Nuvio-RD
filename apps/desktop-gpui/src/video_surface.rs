//! Where libmpv draws the player's picture on Windows: a child window under everything GPUI draws,
//! as the release has one under its overlay. The picture never leaves the graphics card, and HDR
//! and the display's own scaling work as they do there. Elsewhere, and with
//! `NUVIO_GPUI_VIDEO=software`, libmpv hands its frames to GPUI (`presentation.rs`).
//!
//! The window belongs to GPUI's thread and to one player. It goes when the player and its libmpv
//! are both done with it.

#[cfg(windows)]
pub(crate) use native::VideoSurface;

/// There is none on this platform.
#[cfg(not(windows))]
pub(crate) struct VideoSurface(std::convert::Infallible);

#[cfg(not(windows))]
impl VideoSurface {
    pub(crate) fn open(_: Option<isize>) -> Option<Self> {
        None
    }
    pub(crate) fn id(&self) -> i64 {
        match self.0 {}
    }
    pub(crate) fn place(&self, _: isize, _: [i32; 2]) {
        match self.0 {}
    }
}

/// The system's handle of a window, where a surface can go into it.
pub(crate) fn host(window: &gpui::Window) -> Option<isize> {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}

#[cfg(windows)]
mod native {
    use std::{
        cell::Cell,
        sync::{Mutex, OnceLock},
    };
    use windows::{
        Win32::{
            Foundation::{HMODULE, HWND, LPARAM, LRESULT, WPARAM},
            Graphics::{
                Direct3D::D3D_DRIVER_TYPE_HARDWARE,
                Direct3D11::{
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_FEATURE_D3D11_OPTIONS2,
                    D3D11_FEATURE_DATA_D3D11_OPTIONS2, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
                    ID3D11Texture2D,
                },
                Dxgi::{
                    Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT,
                    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGISwapChain1,
                },
                Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH},
            },
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, IsWindow, PostMessageW, RegisterClassExW, SWP_NOACTIVATE,
                SWP_NOCOPYBITS, SWP_NOZORDER, SetParent, SetWindowPos, WM_CLOSE, WNDCLASSEXW, WS_CHILD,
                WS_CLIPSIBLINGS, WS_DISABLED, WS_EX_NOPARENTNOTIFY, WS_VISIBLE,
            },
        },
        core::{PCWSTR, w},
    };

    const CLASS: PCWSTR = w!("NuvioGpuiVideoSurface");

    /// Shared by the player's view, which places it, and its libmpv thread, which draws into it.
    pub(crate) struct VideoSurface {
        window: isize,
        /// Only GPUI's thread asks and changes: the window it is in and its size there.
        placed: Placed,
        backdrop: Mutex<Option<IDXGISwapChain1>>,
    }

    struct Placed(Cell<(isize, [i32; 2])>);
    // SAFETY: `VideoSurface::place` is the only user, on GPUI's thread. The other owner of the
    // surface reads `window` alone.
    unsafe impl Sync for Placed {}

    unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: exactly what the system passed.
        unsafe { DefWindowProcW(window, message, w, l) }
    }

    fn hwnd(raw: isize) -> HWND {
        HWND(raw as *mut _)
    }

    impl VideoSurface {
        /// Call on GPUI's thread, whose message loop the window then uses.
        pub(crate) fn open(host: Option<isize>) -> Option<Self> {
            // Software frames through GPUI are the reliable default on Windows: the child
            // window under GPUI's DirectComposition window can stay invisible on some hybrid/
            // virtual display setups (audio plays while the picture is black). Opt back into the
            // native child surface with `NUVIO_GPUI_VIDEO=window`.
            let native_surface =
                std::env::var("NUVIO_GPUI_VIDEO").as_deref() == Ok("window");
            if cfg!(test) || !native_surface {
                return None;
            }
            let host = host?;
            // SAFETY: standard window creation with static names, on the thread that owns `host`.
            unsafe {
                let instance = GetModuleHandleW(None).ok()?.into();
                static REGISTERED: OnceLock<u16> = OnceLock::new();
                REGISTERED.get_or_init(|| {
                    RegisterClassExW(&WNDCLASSEXW {
                        cbSize: size_of::<WNDCLASSEXW>() as u32,
                        lpfnWndProc: Some(procedure),
                        hInstance: instance,
                        hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                        lpszClassName: CLASS,
                        ..Default::default()
                    })
                });
                // Disabled: the mouse goes past it, and past libmpv's window inside, to GPUI.
                let window = CreateWindowExW(
                    WS_EX_NOPARENTNOTIFY,
                    CLASS,
                    w!(""),
                    WS_CHILD | WS_VISIBLE | WS_DISABLED | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    Some(hwnd(host)),
                    None,
                    Some(instance),
                    None,
                )
                .ok()?;
                Some(Self {
                    window: window.0 as isize,
                    placed: Placed(Cell::new((host, [1, 1]))),
                    backdrop: Mutex::default(),
                })
            }
        }

        /// What libmpv calls `wid`.
        pub(crate) fn id(&self) -> i64 {
            self.window as i64
        }

        /// Fills a window of this app, moving there first if it is in another one. On GPUI's thread.
        pub(crate) fn place(&self, host: isize, size: [i32; 2]) {
            let size = size.map(|n| n.max(1));
            let (parent, before) = self.placed.0.replace((host, size));
            if (parent, before) == (host, size) {
                return;
            }
            // SAFETY: moves and resizes a window of this thread within a live one of the same thread.
            unsafe {
                if !IsWindow(Some(hwnd(self.window))).as_bool() {
                    return;
                }
                if parent != host {
                    let _ = SetParent(hwnd(self.window), Some(hwnd(host)));
                }
                let _ = SetWindowPos(
                    hwnd(self.window),
                    None,
                    0,
                    0,
                    size[0],
                    size[1],
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS,
                );
            }
        }
    }

    impl VideoSurface {
        /// On the player's thread, before libmpv starts: puts black under the picture. Windows of
        /// GPUI's have nothing behind them, so without it the desktop shows where libmpv has not
        /// caught up with a new size, and between its last picture and the next thing on screen.
        /// Whether the graphics card shares the processor's memory (`unified_memory_gpu` in the
        /// release's `win32_util.rs`): libmpv then uses its fast profile.
        pub(crate) fn prepare(&self) -> bool {
            let Some(device) = device() else {
                return false;
            };
            if let Ok(black) = black(&device, hwnd(self.window))
                && let Ok(mut backdrop) = self.backdrop.lock()
            {
                *backdrop = Some(black);
            }
            integrated(&device)
        }
    }

    impl Drop for VideoSurface {
        fn drop(&mut self) {
            if let Ok(backdrop) = self.backdrop.get_mut() {
                *backdrop = None;
            }
            // Only its own thread may destroy a window; its default procedure does that here.
            // SAFETY: posting to a window that may already be gone fails without an effect.
            let _ = unsafe { PostMessageW(Some(hwnd(self.window)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    fn device() -> Option<ID3D11Device> {
        let mut device = None;
        // SAFETY: the out-parameter lives on this stack frame.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        }
        .ok()
        .and(device)
    }

    fn integrated(device: &ID3D11Device) -> bool {
        let mut options = D3D11_FEATURE_DATA_D3D11_OPTIONS2::default();
        // SAFETY: `options` is the structure of this feature, and the size is its own.
        let known = unsafe {
            device.CheckFeatureSupport(
                D3D11_FEATURE_D3D11_OPTIONS2,
                (&raw mut options).cast(),
                size_of::<D3D11_FEATURE_DATA_D3D11_OPTIONS2>() as u32,
            )
        };
        known.is_ok() && options.UnifiedMemoryArchitecture.as_bool()
    }

    /// A few black pixels that the system stretches over the window, whatever size it gets.
    fn black(device: &ID3D11Device, window: HWND) -> windows::core::Result<IDXGISwapChain1> {
        const SIDE: u32 = 8;
        // SAFETY: a window of this app, and objects made here.
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let chain = factory.CreateSwapChainForHwnd(
                device,
                window,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: SIDE,
                    Height: SIDE,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                    ..Default::default()
                },
                None,
                None,
            )?;
            factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER)?;
            let picture: ID3D11Texture2D = chain.GetBuffer(0)?;
            let mut target = None;
            device.CreateRenderTargetView(&picture, None, Some(&mut target))?;
            if let Some(target) = target {
                device
                    .GetImmediateContext()?
                    .ClearRenderTargetView(&target, &[0., 0., 0., 1.]);
            }
            chain.Present(0, DXGI_PRESENT(0)).ok()?;
            Ok(chain)
        }
    }
}
