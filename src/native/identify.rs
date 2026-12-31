//! Temporary click-through labels. Windows retains the final bitmap only
//! while each label is visible. There is no polling or background surface.
use super::*;
use barlets::{screens::Display, view::Ui};

pub(crate) struct Label(HWND);

impl Drop for Label {
    fn drop(&mut self) {
        // We create and dispose these windows on the controller's UI thread.
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

impl Label {
    pub(crate) fn new(
        class: &str,
        title: &str,
        point: POINT,
        surface: &Surface,
        alpha: u8,
    ) -> Option<Self> {
        let class = wide(class);
        let instance = unsafe { GetModuleHandleW(null()) };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if unsafe { RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS } {
            return None;
        }
        let (width, height) = surface.size();
        let (width, height) = (width as i32, height as i32);
        // These are independent, non-activating top-level windows with a
        // default window proc. No pointers to Rust data cross this boundary.
        let raw = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW
                    | WS_EX_LAYERED
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST,
                class.as_ptr(),
                wide(title).as_ptr(),
                WS_POPUP,
                point.x,
                point.y,
                width,
                height,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };

        if raw.is_null() {
            return None;
        }
        let label = Self(raw);
        // Supply the first frame's opacity before the window can be shown.
        if !label.paint(surface, alpha) {
            return None;
        }
        unsafe {
            ShowWindow(raw, SW_SHOWNOACTIVATE);
        }
        Some(label)
    }
    pub(crate) fn paint(&self, surface: &Surface, alpha: u8) -> bool {
        // This layered window and surface both belong to the controller thread.
        unsafe { surface.present_alpha(self.0, alpha) }
    }
}

pub(crate) fn show(class: &str, screens: &[Display], light: bool) -> Vec<Label> {
    let class = format!("{class}.Identify");
    let mut labels = Vec::new();
    for (index, d) in screens.iter().enumerate().filter(|(_, d)| d.connected()) {
        let dpi = d.dpi.clamp(96, 768);
        let number = index + 1;
        let Some(surface) = Ui::display_label(number, *d, light) else {
            continue;
        };
        let (w, h) = surface.size();
        let (width, height) = (w as i32, h as i32);
        let margin = px(26, dpi)
            .min((d.width - width).max(0))
            .min((d.height - height).max(0));
        let point = POINT {
            x: d.x + margin,
            y: d.y + margin,
        };
        if let Some(label) = Label::new(&class, &format!("Barlets {number}"), point, &surface, 255)
        {
            labels.push(label);
        }
    }
    labels
}
