//! DirectWrite provides native shaping, natural spacing, ellipsis and fallback for music metadata.
//! The software-only DC is a reusable glyph mask. It has no swap chain or GPU render loop.
use super::{DT_CENTER, DT_RIGHT, Label, R, Surface};
use crate::i18n::{Language, language};
use std::cell::{OnceCell, RefCell};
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
    core::{IUnknown, PCWSTR, Result, w},
};

static ONEST: &[u8] = include_bytes!("../../assets/fonts/Onest.ttf");

// DirectWrite retains this independent COM object instead of copying ONEST.
// It must never hold a reference back to the loader or the factory.
#[windows::core::implement()]
struct StaticFontOwner;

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
        // The immutable font data in the executable outlives every owner reference.
        unsafe {
            let factory = base.cast::<IDWriteFactory5>()?;
            let loader = factory.CreateInMemoryFontFileLoader()?;
            factory.RegisterFontFileLoader(&loader)?;
            let reg = Registration { factory, loader };
            let owner: IUnknown = StaticFontOwner.into();
            let file = reg.loader.CreateInMemoryFontFileReference(
                base,
                ONEST.as_ptr().cast(),
                ONEST.len() as u32,
                &owner,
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
#[derive(Clone)]
struct Renderer {
    dc: ID2D1DCRenderTarget,
    white: ID2D1SolidColorBrush,
}
impl Renderer {
    fn new(factory: &IDWriteFactory) -> Result<Self> {
        // All COM objects are created and released on the window thread.
        unsafe {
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
            Ok(Self { dc, white })
        }
    }
}

// DirectWrite uses the locale for OpenType shaping and system font fallback.
// In particular, Chinese and Japanese share code points but not glyph forms.
fn text_locale(lang: Language) -> PCWSTR {
    match lang {
        Language::System => text_locale(lang.resolve()),
        Language::En => w!("en-US"),
        Language::Ru => w!("ru-RU"),
        Language::Uk => w!("uk-UA"),
        Language::Be => w!("be-BY"),
        Language::Pl => w!("pl-PL"),
        Language::Es => w!("es-ES"),
        Language::De => w!("de-DE"),
        Language::Fr => w!("fr-FR"),
        Language::Pt => w!("pt-BR"),
        Language::It => w!("it-IT"),
        Language::Tr => w!("tr-TR"),
        Language::Zh => w!("zh-CN"),
        Language::Ja => w!("ja-JP"),
        Language::Ko => w!("ko-KR"),
    }
}

/// DirectWrite accepts counted strings, including embedded NULs.
/// Most labels fit on the stack. Preserve the full text for longer titles.
fn text_units<'a>(s: &str, buffer: &'a mut [u16; 128]) -> std::borrow::Cow<'a, [u16]> {
    if s.len() > buffer.len() {
        return std::borrow::Cow::Owned(s.encode_utf16().collect());
    }
    let mut n = 0;
    for unit in s.encode_utf16() {
        buffer[n] = unit;
        n += 1;
    }
    std::borrow::Cow::Borrowed(&buffer[..n])
}

struct Engine {
    factory: IDWriteFactory,
    renderer: OnceCell<Option<Renderer>>,
    language: Language,
    formats: std::collections::BTreeMap<(u32, i32, i32, bool), IDWriteTextFormat>,
    embedded: Option<Embedded>,
}
impl Engine {
    fn new() -> Result<Self> {
        // The shared DirectWrite factory and its formats stay on this thread.
        let factory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self {
            embedded: Embedded::new(&factory).ok(),
            factory,
            renderer: OnceCell::new(),
            language: language(),
            formats: Default::default(),
        })
    }
    // Measuring a label before the first Surface needs DirectWrite alone. Cache
    // a failed target creation too, so the GDI fallback reserves the right scale.
    fn renderer(&self) -> Option<&Renderer> {
        self.renderer
            .get_or_init(|| Renderer::new(&self.factory).ok())
            .as_ref()
    }
    fn format(
        &mut self,
        dpi: u32,
        size: i32,
        weight: i32,
        icon: bool,
    ) -> Result<IDWriteTextFormat> {
        // A live Surface can survive a language change. Keep one bounded cache
        // for the active locale, shared by measurement and drawing.
        let lang = language();
        if self.language != lang {
            self.formats.clear();
            self.language = lang;
        }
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
                    text_locale(lang),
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
        let mut buf = [0; 128];
        let units = text_units(text, &mut buf);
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
    fn draw<'a>(
        &mut self,
        mask: &mut Surface,
        dpi: u32,
        labels: impl IntoIterator<Item = (&'a Label, R)>,
    ) -> Result<()> {
        // Keep the COM handles alive independently while retrieving formats.
        // Every slot is a clipped, non-overlapping rectangle inside the DIB.
        let renderer = self
            .renderer()
            .ok_or(windows::Win32::Foundation::E_FAIL)?
            .clone();
        unsafe {
            renderer.dc.BindDC(
                HDC(mask.dc),
                &RECT {
                    left: 0,
                    top: 0,
                    right: mask.w as i32,
                    bottom: mask.h as i32,
                },
            )?;
            renderer.dc.BeginDraw();
            renderer.dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 1.,
            }));
            // EndDraw must also run if DirectWrite rejects one of the formats.
            let result = labels
                .into_iter()
                .try_for_each(|(l, R(x, y, w, h))| -> Result<()> {
                    let font = self.format(dpi, l.size, l.weight, l.icon)?;
                    font.SetTextAlignment(match l.align {
                        DT_CENTER => DWRITE_TEXT_ALIGNMENT_CENTER,
                        DT_RIGHT => DWRITE_TEXT_ALIGNMENT_TRAILING,
                        _ => DWRITE_TEXT_ALIGNMENT_LEADING,
                    })?;
                    let draw = D2D_RECT_F {
                        left: x as f32,
                        top: y as f32,
                        right: (x + w) as f32,
                        bottom: (y + h) as f32,
                    };
                    let mut buf = [0; 128];
                    let text = text_units(&l.text, &mut buf);
                    renderer.dc.DrawText(
                        &text,
                        &font,
                        &draw,
                        &renderer.white,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    Ok(())
                });
            renderer.dc.EndDraw(None, None)?;
            let _ = GdiFlush();
            result
        }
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
        self.0
            .as_ref()
            .is_some_and(|e| e.borrow().renderer().is_some())
    }
    pub(super) fn mask(&self, m: &mut Surface, l: &Label, dpi: u32) -> bool {
        let r = l.rect.scaled(dpi);
        self.masks(m, dpi, [(l, R(0, 0, r.right - r.left, r.bottom - r.top))])
    }
    pub(super) fn masks<'a>(
        &self,
        m: &mut Surface,
        dpi: u32,
        runs: impl IntoIterator<Item = (&'a Label, R)>,
    ) -> bool {
        self.0
            .as_ref()
            .is_some_and(|e| e.borrow_mut().draw(m, dpi, runs).is_ok())
    }
    pub(super) fn width(&self, text: &str, dpi: u32, size: i32, weight: i32) -> Option<i32> {
        self.0
            .as_ref()?
            .borrow_mut()
            .width(text, dpi, size, weight)
            .ok()
    }
}

#[test]
fn measuring_a_caption_needs_no_drawing_target() -> Result<()> {
    let mut engine = Engine::new()?;
    let width = engine.width("Лимиты 81%", 120, 13, 600)?;
    assert!(width > 0);
    assert!(engine.renderer.get().is_none());
    assert!(engine.renderer().is_some());
    assert_eq!(engine.width("Лимиты 81%", 120, 13, 600)?, width);
    Ok(())
}

#[test]
fn cached_formats_follow_language_changes_at_the_same_dpi() -> Result<()> {
    use crate::i18n::set_language;

    let previous = language();
    let mut engine = Engine::new()?;
    for (lang, expected) in [
        (Language::Ru, "ru-RU"),
        (Language::Uk, "uk-UA"),
        (Language::Be, "be-BY"),
        (Language::Pl, "pl-PL"),
        (Language::Zh, "zh-CN"),
        (Language::Ja, "ja-JP"),
        (Language::Ko, "ko-KR"),
        (Language::Tr, "tr-TR"),
        (Language::En, "en-US"),
        (Language::Es, "es-ES"),
        (Language::De, "de-DE"),
        (Language::Fr, "fr-FR"),
        (Language::Pt, "pt-BR"),
        (Language::It, "it-IT"),
        (Language::Ru, "ru-RU"),
    ] {
        set_language(lang);
        assert!(engine.width(lang.native_name(), 120, 14, 600)? > 0);
        let format = engine.format(120, 14, 600, false)?;
        let mut name = [0u16; 32];
        // The format owns the locale and DirectWrite checks the supplied capacity.
        let len = unsafe {
            format.GetLocaleName(&mut name)?;
            format.GetLocaleNameLength() as usize
        };
        let actual = String::from_utf16_lossy(&name[..len]);
        assert!(actual.eq_ignore_ascii_case(expected), "{lang:?}: {actual}");
        assert_eq!(engine.formats.len(), 1);
    }
    set_language(previous);
    Ok(())
}

#[test]
fn failed_renderer_selects_gdi_even_with_directwrite() -> Result<()> {
    let engine = Engine::new()?;
    assert!(engine.renderer.set(None).is_ok());
    let fonts = Fonts(Some(Rc::new(RefCell::new(engine))));
    assert!(!fonts.available());
    Ok(())
}

#[test]
fn onest_stream_uses_the_embedded_bytes() -> Result<()> {
    let engine = Engine::new()?;
    let font = engine.embedded.as_ref().expect("private Onest");
    // Keep the collection and file alive while borrowing the loader's key and fragment.
    unsafe {
        let face = font
            .collection
            .GetFontFamily(0)?
            .GetFont(0)?
            .CreateFontFace()?;
        let mut file = None;
        let mut count = 1;
        face.GetFiles(&mut count, Some(&mut file))?;
        let file = file.expect("one font file");
        let (mut key, mut len) = (std::ptr::null_mut(), 0);
        file.GetReferenceKey(&mut key, &mut len)?;
        let stream = file.GetLoader()?.CreateStreamFromKey(key, len)?;
        let (mut bytes, mut context) = (std::ptr::null_mut(), std::ptr::null_mut());
        stream.ReadFileFragment(&mut bytes, 0, ONEST.len() as u64, &mut context)?;
        let borrowed = bytes.cast_const() == ONEST.as_ptr().cast();
        stream.ReleaseFileFragment(context);
        assert!(borrowed, "DirectWrite copied the embedded font");
    }
    Ok(())
}

#[test]
fn small_and_long_captions_keep_exact_utf16_units() {
    for s in [
        "".into(),
        "Crème\0 brûlée".into(),
        "Музыка 👨‍👧‍👦".into(),
        "中文".repeat(90),
        "a".repeat(128),
        "a".repeat(129),
    ] {
        let mut buf = [0; 128];
        let units = text_units(&s, &mut buf);
        assert!(units.iter().copied().eq(s.encode_utf16()));
        assert_eq!(
            matches!(units, std::borrow::Cow::Borrowed(_)),
            s.len() <= buf.len()
        );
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
