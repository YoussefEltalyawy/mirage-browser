//! A WebView2 hosted as a DirectComposition visual ("visual hosting"). Unlike windowed
//! WebViews, visuals can be clipped with anti-aliased rounded corners, layered under or over
//! other visuals (the chrome UI draws over pages), faded and moved on the GPU.

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::CreateCoreWebView2CompositionControllerCompletedHandler;
use windows::core::{Interface, Result, HSTRING};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::DirectComposition::*;
use std::time::Instant;

use crate::state::WindowId;

#[derive(Clone, Copy)]
struct Slide {
    from: f32,
    to: f32,
    start: Instant,
    ms: f64,
}

pub struct View {
    pub win: WindowId,
    pub ctl: ICoreWebView2Controller,
    pub comp: ICoreWebView2CompositionController,
    pub core: ICoreWebView2,
    pub visual: IDCompositionVisual2,
    clip: IDCompositionRectangleClip,
    /// Position in window client coordinates, physical pixels.
    pub rect: RECT,
    pub visible: bool,
    /// The window is covered or minimized: hidden from Chromium, but still the shown tab.
    paused: bool,
    /// The DComp visual is detached from the tree while the WebView2 stays
    /// "visible" — background agent pages keep rendering without being seen.
    gpu_hidden: bool,
    dcomp: IDCompositionDesktopDevice,
    slide: Option<Slide>,
}

/// Creates a composition controller asynchronously; `done` runs on the UI thread.
pub fn create(
    env: &ICoreWebView2Environment,
    hwnd: HWND,
    profile: Option<&str>,
    private: bool,
    done: impl FnOnce(Result<ICoreWebView2CompositionController>) + 'static,
) -> Result<()> {
    let mut done = Some(done);
    let handler = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(move |res, comp| {
        if let Some(done) = done.take() {
            done(res.and_then(|()| comp.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))));
        }
        Ok(())
    }));
    unsafe {
        let env10: ICoreWebView2Environment10 = env.cast()?;
        let opts = env10.CreateCoreWebView2ControllerOptions()?;
        if private {
            opts.SetIsInPrivateModeEnabled(true)?;
        }
        if let Some(name) = profile {
            opts.SetProfileName(&HSTRING::from(name))?;
        }
        env10.CreateCoreWebView2CompositionControllerWithOptions(hwnd, &opts, &handler)
    }
}

impl View {
    /// Wraps a freshly created controller, attaching it to a new visual under `parent`.
    pub fn new(
        comp: ICoreWebView2CompositionController,
        win: WindowId,
        dcomp: &IDCompositionDesktopDevice,
        parent: &IDCompositionVisual2,
        transparent: bool,
    ) -> Result<Self> {
        unsafe {
            let visual = dcomp.CreateVisual()?;
            // NULL reference + insertAbove=FALSE places the visual in front of all siblings.
            parent.AddVisual(&visual, false, None)?;
            comp.SetRootVisualTarget(&visual)?;
            let clip = dcomp.CreateRectangleClip()?;
            visual.SetClip(&clip)?;
            let ctl: ICoreWebView2Controller = comp.cast()?;
            if transparent {
                ctl.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 0, R: 0, G: 0, B: 0 })?;
            }
            let core = ctl.CoreWebView2()?;
            Ok(Self {
                win,
                ctl,
                comp,
                core,
                visual,
                clip,
                rect: RECT::default(),
                visible: true,
                paused: false,
                gpu_hidden: false,
                dcomp: dcomp.clone(),
                slide: None,
            })
        }
    }

    /// Positions the view and clips it to a rounded rect (`radius` 0 for square).
    pub fn set_rect(&mut self, rect: RECT, radius: f32) {
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        if w <= 0 || h <= 0 {
            return;
        }
        let active_slide = self.slide.filter(|slide| slide.start.elapsed().as_secs_f64() * 1000.0 < slide.ms);
        let current_x = active_slide.map(|_| self.current_x());
        let changed = rect != self.rect;
        self.rect = rect;
        if let Some(slide) = active_slide {
            if rect.left as f32 != slide.to {
                let remaining_ms = (slide.ms - slide.start.elapsed().as_secs_f64() * 1000.0).max(80.0);
                self.slide_from(current_x.unwrap_or(rect.left as f32), remaining_ms);
            }
        } else {
            self.slide = None;
        }
        unsafe {
            if active_slide.is_none() {
                let _ = self.visual.SetOffsetX2(rect.left as f32);
            }
            let _ = self.visual.SetOffsetY2(rect.top as f32);
            // Bounds carry the real client position too: WebView2 places its own popups
            // (context menus, <select>, autofill, IME) from them. Mouse input stays view-local.
            if changed {
                let _ = self.ctl.SetBounds(rect);
            }
            self.set_clip(w as f32, h as f32, radius);
        }
    }

    pub fn current_x(&self) -> f32 {
        let Some(slide) = self.slide else {
            return self.rect.left as f32;
        };
        let u = (slide.start.elapsed().as_secs_f64() * 1000.0 / slide.ms).clamp(0.0, 1.0) as f32;
        if u >= 1.0 {
            self.rect.left as f32
        } else {
            slide.from + (slide.to - slide.from) * (1.0 - (1.0 - u).powi(3))
        }
    }

    unsafe fn set_clip(&self, w: f32, h: f32, r: f32) {
        let c = &self.clip;
        let _ = c.SetLeft2(0.0);
        let _ = c.SetTop2(0.0);
        let _ = c.SetRight2(w);
        let _ = c.SetBottom2(h);
        let _ = c.SetTopLeftRadiusX2(r);
        let _ = c.SetTopLeftRadiusY2(r);
        let _ = c.SetTopRightRadiusX2(r);
        let _ = c.SetTopRightRadiusY2(r);
        let _ = c.SetBottomLeftRadiusX2(r);
        let _ = c.SetBottomLeftRadiusY2(r);
        let _ = c.SetBottomRightRadiusX2(r);
        let _ = c.SetBottomRightRadiusY2(r);
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.apply_visibility();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.paused != paused {
            self.paused = paused;
            self.apply_visibility();
        }
    }

    fn apply_visibility(&self) {
        unsafe {
            let _ = self.ctl.SetIsVisible(self.visible && !self.paused);
        }
    }

    pub fn is_gpu_hidden(&self) -> bool {
        self.gpu_hidden
    }

    /// Detaches (or re-attaches) the visual while the WebView2 keeps rendering.
    /// Used for agent task-space tabs that run in the background.
    pub fn set_gpu_hidden(&mut self, parent: &IDCompositionVisual2, hidden: bool) {
        if self.gpu_hidden == hidden {
            return;
        }
        self.gpu_hidden = hidden;
        unsafe {
            if hidden {
                let _ = parent.RemoveVisual(&self.visual);
            } else {
                let _ = parent.AddVisual(&self.visual, false, None);
            }
        }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.visible && !self.gpu_hidden && x >= self.rect.left && x < self.rect.right && y >= self.rect.top && y < self.rect.bottom
    }

    pub fn focus(&self) {
        unsafe {
            let _ = self.ctl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    pub fn close(self, parent: &IDCompositionVisual2) {
        unsafe {
            let _ = self.ctl.Close();
            let _ = parent.RemoveVisual(&self.visual);
        }
    }

    pub fn close_detached(self) {
        unsafe {
            let _ = self.ctl.Close();
        }
    }

    /// Moves this view to the top of its parent's z-order.
    pub fn raise(&mut self, parent: &IDCompositionVisual2) {
        self.gpu_hidden = false;
        unsafe {
            let _ = parent.RemoveVisual(&self.visual);
            let _ = parent.AddVisual(&self.visual, false, None);
        }
    }

    pub fn fade_in(&self, dcomp: &IDCompositionDesktopDevice, ms: f64) {
        unsafe {
            if let Ok(v3) = self.visual.cast::<IDCompositionVisual3>() {
                if let Some(anim) = ease_out(dcomp, 0.0, 1.0, ms) {
                    let _ = v3.SetOpacity(&anim);
                }
            }
        }
    }

    /// Slides horizontally from `from_x` to the current position (GPU only; no page relayout).
    pub fn slide_from(&mut self, from_x: f32, ms: f64) {
        let to = self.rect.left as f32;
        if let Some(anim) = ease_out(&self.dcomp, from_x, to, ms) {
            unsafe {
                let _ = self.visual.SetOffsetX(&anim);
            }
            self.slide = Some(Slide { from: from_x, to, start: Instant::now(), ms });
        } else {
            self.slide = None;
            unsafe {
                let _ = self.visual.SetOffsetX2(to);
            }
        }
    }
}

/// Ease-out cubic `from → to` over `ms`: v(t) = from + Δ(3u − 3u² + u³), u = t/d.
pub fn ease_out(dcomp: &IDCompositionDesktopDevice, from: f32, to: f32, ms: f64) -> Option<IDCompositionAnimation> {
    unsafe {
        let anim = dcomp.CreateAnimation().ok()?;
        let d = ms / 1000.0;
        let delta = (to - from) as f64;
        let _ = anim.AddCubic(0.0, from, (3.0 * delta / d) as f32, (-3.0 * delta / (d * d)) as f32, (delta / (d * d * d)) as f32);
        let _ = anim.End(d, to);
        Some(anim)
    }
}
