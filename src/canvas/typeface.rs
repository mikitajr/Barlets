//! DirectWrite provides native shaping, natural spacing, ellipsis and fallback for music metadata.
//! The software-only DC is a reusable glyph mask. It has no swap chain or GPU render loop.
use super::{DT_CENTER, DT_RIGHT, Label, Surface};
use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{GdiFlush, HDC},
        },
    },
    core::{Result, w},
};

// The family is private to the renderer. No system installation, registry change
// or network access. Drop the collection before unregistering the loader.
struct Registration {
    factory: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
}
impl Drop for Registration {
    fn drop(&mut self) {
        // Registered exactly once by Embedded::new on this thread.
        unsafe {
            let _ = self.factory.UnregisterFontFileLoader(&self.loader);
        }
    }
}
struct Embedded {
    collection: IDWriteFontCollection,
    _registration: Registration,
}
impl Embedded {
    fn new(base: &IDWriteFactory) -> Result<Self> {
        use windows::core::Interface;
        const FONT: &[u8] = include_bytes!("../../assets/fonts/Onest.ttf");
        // The font data is static and read-only. With a null owner DirectWrite
        // takes a private copy and never keeps pointers into an expiring buffer.
        unsafe {
            let factory = base.cast::<IDWriteFactory5>()?;
            let loader = factory.CreateInMemoryFontFileLoader()?;
            factory.RegisterFontFileLoader(&loader)?;
            let reg = Registration { factory, loader };
            let file = reg.loader.CreateInMemoryFontFileReference(
                base,
                FONT.as_ptr().cast(),
                FONT.len() as u32,
                None,
            )?;
            let builder = reg.factory.CreateFontSetBuilder()?;
            builder.AddFontFile(&file)?;
            let set = builder.CreateFontSet()?;
            let collection = reg
                .factory
                .CreateFontCollectionFromFontSet(&set)?
                .cast::<IDWriteFontCollection>()?;
            let mut family = 0;
            let mut exists = windows_core::BOOL::default();
            collection.FindFamilyName(w!("Onest"), &mut family, &mut exists)?;
            if !exists.as_bool() {
                return Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_FAIL,
                ));
            }
            Ok(Self {
                collection,
                _registration: reg,
            })
        }
    }
}
struct Engine {
    factory: IDWriteFactory,
    dc: ID2D1DCRenderTarget,
    white: ID2D1SolidColorBrush,
    formats: std::collections::BTreeMap<(u32, i32, i32, bool), IDWriteTextFormat>,
    embedded: Option<Embedded>,
}
impl Engine {
    fn new() -> Result<Self> {
        // All COM objects are created and released on the window thread.
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dc = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            let white = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.,
                    g: 1.,
                    b: 1.,
                    a: 1.,
                },
                None,
            )?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let params = factory.CreateCustomRenderingParams(
                1.9,
                0.65,
                0.,
                DWRITE_PIXEL_GEOMETRY_FLAT,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
            )?;
            dc.SetTextRenderingParams(&params);
            Ok(Self {
                embedded: Embedded::new(&factory).ok(),
                factory,
                dc,
                white,
                formats: Default::default(),
            })
        }
    }
    fn format(
        &mut self,
        dpi: u32,
        size: i32,
        weight: i32,
        icon: bool,
    ) -> Result<IDWriteTextFormat> {
        // Formats live on the same thread as the factory.
        unsafe {
            let weight = if icon { 400 } else { weight.max(500) };
            let key = (dpi, size, weight, icon);
            let font = if let Some(f) = self.formats.get(&key) {
                f.clone()
            } else {
                let face = if icon {
                    w!("Segoe Fluent Icons")
                } else if self.embedded.is_some() {
                    w!("Onest")
                } else {
                    w!("Segoe UI")
                };
                let fmt = self.factory.CreateTextFormat(
                    face,
                    self.embedded
                        .as_ref()
                        .filter(|_| !icon)
                        .map(|font| &font.collection),
                    DWRITE_FONT_WEIGHT(weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size as f32 * dpi as f32 / 96.,
                    w!("ru-RU"),
                )?;
                fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                if !icon {
                    let dots = self.factory.CreateEllipsisTrimmingSign(&fmt)?;
                    fmt.SetTrimming(
                        &DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        },
                        &dots,
                    )?;
                }
                if self.formats.len() >= 64 {
                    self.formats.clear();
                }
                self.formats.insert(key, fmt.clone());
                fmt
            };

            Ok(font)
        }
    }
    fn width(&mut self, text: &str, dpi: u32, size: i32, weight: i32) -> Result<i32> {
        let font = self.format(dpi, size, weight, false)?;
        let units: Vec<_> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // DirectWrite borrows the UTF-16 slice only for layout construction.
        unsafe {
            font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let layout = self
                .factory
                .CreateTextLayout(&units, &font, 16384., 4096.)?;
            layout.GetMetrics(&mut metrics)?;
        }
        Ok((metrics.width * 96. / dpi as f32).ceil() as i32)
    }
    fn draw(&mut self, mask: &mut Surface, l: &Label, dpi: u32) -> Result<()> {
        // The entire scratch DIB is owned by mask. The bound rectangle never exceeds it.
        unsafe {
            let font = self.format(dpi, l.size, l.weight, l.icon)?;
            font.SetTextAlignment(match l.align {
                DT_CENTER => DWRITE_TEXT_ALIGNMENT_CENTER,
                DT_RIGHT => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            })?;
            let r = l.rect.scaled(dpi);
            let draw = D2D_RECT_F {
                left: 0.,
                top: 0.,
                right: (r.right - r.left) as f32,
                bottom: (r.bottom - r.top) as f32,
            };
            let text: Vec<u16> = l.text.encode_utf16().collect();
            self.dc.BindDC(
                HDC(mask.dc),
                &RECT {
                    left: 0,
                    top: 0,
                    right: mask.w as i32,
                    bottom: mask.h as i32,
                },
            )?;
            self.dc.BeginDraw();
            self.dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 1.,
            }));
            self.dc.DrawText(
                &text,
                &font,
                &draw,
                &self.white,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.dc.EndDraw(None, None)?;
            let _ = GdiFlush();
        }
        Ok(())
    }
}

// A TLS destructor on Windows can run under the loader lock. Keep only a weak reference
// there so the last owned Surface releases the COM resources on the ordinary Rust stack.
use std::rc::{Rc, Weak};
thread_local! {static SHARED:RefCell<Weak<RefCell<Engine>>>=const{RefCell::new(Weak::new())};}
pub(super) struct Fonts(Option<Rc<RefCell<Engine>>>);
impl Fonts {
    pub(super) fn new() -> Self {
        if let Some(current) = SHARED.with(|c| c.borrow().upgrade()) {
            return Self(Some(current));
        }
        let engine = Engine::new().ok().map(|e| Rc::new(RefCell::new(e)));
        if let Some(e) = &engine {
            SHARED.with(|c| *c.borrow_mut() = Rc::downgrade(e));
        }
        Self(engine)
    }
    pub(super) fn available(&self) -> bool {
        self.0.is_some()
    }
    pub(super) fn mask(&self, m: &mut Surface, l: &Label, dpi: u32) -> bool {
        self.0
            .as_ref()
            .is_some_and(|e| e.borrow_mut().draw(m, l, dpi).is_ok())
    }
    pub(super) fn width(&self, text: &str, dpi: u32, size: i32, weight: i32) -> Option<i32> {
        self.0
            .as_ref()?
            .borrow_mut()
            .width(text, dpi, size, weight)
            .ok()
    }
}

// Confirm the actual selected family rather than assuming a successful layout
// means that Windows found the requested font.
#[test]
fn selects_private_onest_without_system_installation() -> Result<()> {
    let mut engine = Engine::new()?;
    for weight in [500, 600, 700] {
        let text = engine.format(120, 14, weight, false)?;
        let mut name = [0u16; 96];
        unsafe {
            text.GetFontFamilyName(&mut name)?;
            let n = text.GetFontFamilyNameLength() as usize;
            assert_eq!(String::from_utf16_lossy(&name[..n]), "Onest");
            assert_eq!(text.GetFontWeight().0, weight);
        }
    }
    Ok(())
}
