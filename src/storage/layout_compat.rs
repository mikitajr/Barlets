//! Keep rollback readers on the six/seven/eight-slot shapes they understand.
//! Full eleven-slot values live in v4, including every screen-local layout and
//! destination pin. Projection removes links to widgets absent in each reader.
use crate::layout::{ALL, Anchor, Anchors, N, Widget};
use crate::screens::Route;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const LEGACY_6: usize = Widget::Downloads as usize;
const LEGACY_7: usize = Widget::Speaker as usize;
const LEGACY_8: usize = Widget::Brightness as usize;
const VERSIONS: [(&str, usize); 4] = [
    ("", LEGACY_6),
    ("_v2", LEGACY_7),
    ("_v3", LEGACY_8),
    ("_v4", N),
];

fn omit_widget(anchors: &mut [Anchor], omitted: Widget) {
    let omit_idx = omitted as usize;
    let fallback = anchors[omit_idx];
    let defaults = Anchors::default().0;
    for (i, slot) in anchors[..omit_idx].iter_mut().enumerate() {
        if matches!(slot, Anchor::Before(w) | Anchor::After(w) if *w == omitted) {
            *slot = match fallback {
                Anchor::Before(w) | Anchor::After(w) if w == omitted || w as usize == i => {
                    defaults[i]
                }
                at => at,
            };
        }
    }
}

fn anchors_at(value: &Value, count: usize) -> serde_json::Result<Value> {
    let mut anchors = Anchors::deserialize(value)?.0;
    for &widget in ALL[count..].iter().rev() {
        omit_widget(&mut anchors, widget);
    }
    serde_json::to_value(&anchors[..count])
}

#[derive(Clone, Copy)]
enum Shape {
    Anchors,
    Routes,
    Pins,
    Layouts,
}
impl Shape {
    fn project(self, full: &Value, count: usize) -> serde_json::Result<Value> {
        match self {
            Self::Anchors => anchors_at(full, count),
            Self::Routes | Self::Pins => {
                Ok(Value::Array(full.as_array().unwrap()[..count].to_vec()))
            }
            Self::Layouts => {
                let mut layouts = serde_json::Map::new();
                for (id, anchors) in full.as_object().unwrap() {
                    layouts.insert(id.clone(), anchors_at(anchors, count)?);
                }
                Ok(Value::Object(layouts))
            }
        }
    }
    fn valid(self, value: &Value, count: usize) -> bool {
        let length = |v: &Value| v.as_array().is_some_and(|a| a.len() == count);
        match self {
            Self::Anchors => length(value) && Anchors::deserialize(value).is_ok(),
            Self::Routes => length(value) && Vec::<Route>::deserialize(value).is_ok(),
            Self::Pins => length(value) && Vec::<Vec<u64>>::deserialize(value).is_ok(),
            Self::Layouts => value.as_object().is_some_and(|map| {
                map.values().all(length) && BTreeMap::<u64, Anchors>::deserialize(value).is_ok()
            }),
        }
    }
}

fn project(value: &mut Value, field: &str, shape: Shape) -> serde_json::Result<()> {
    let Some(full) = value.get(field).cloned() else {
        return Ok(());
    };
    if !shape.valid(&full, N) {
        return Ok(());
    }
    for (suffix, count) in VERSIONS {
        value[format!("{field}{suffix}")] = shape.project(&full, count)?;
    }
    Ok(())
}

pub(super) fn encode(cfg: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    let mut value = serde_json::to_value(cfg)?;
    project(&mut value, "positions", Shape::Anchors)?;
    if let Some(screens) = value.get_mut("screens") {
        project(screens, "routes", Shape::Routes)?;
        project(screens, "secondary", Shape::Anchors)?;
        project(screens, "pinned", Shape::Pins)?;
        project(screens, "layouts", Shape::Layouts)?;
    }
    serde_json::to_vec(&value)
}

pub(super) fn restore(value: &mut Value) {
    fn prefer(value: &mut Value, field: &str, shape: Shape) {
        let mut selected = None;
        for (suffix, count) in VERSIONS.into_iter().skip(1).rev() {
            let ext = value
                .as_object_mut()
                .and_then(|o| o.remove(&format!("{field}{suffix}")));
            if selected.is_none()
                && let Some(full) = ext
                && shape.valid(&full, count)
            {
                selected = Some(full);
            }
        }
        if let Some(full) = selected {
            value[field] = full;
        }
    }
    prefer(value, "positions", Shape::Anchors);
    if let Some(screens) = value.get_mut("screens") {
        prefer(screens, "routes", Shape::Routes);
        prefer(screens, "secondary", Shape::Anchors);
        prefer(screens, "pinned", Shape::Pins);
        prefer(screens, "layouts", Shape::Layouts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Preset;

    fn fixture() -> Value {
        let mut primary = Preset::Left.anchors();
        primary.0[0] = Anchor::After(Widget::System);
        primary.0[Widget::System as usize] = Anchor::After(Widget::Timers);
        primary.0[Widget::Timers as usize] = Anchor::Before(Widget::Brightness);
        primary.0[Widget::Brightness as usize] = Anchor::Left(317);
        let secondary = Preset::Right.anchors();
        let routes: Vec<_> = (0..N)
            .map(|i| [Route::Primary, Route::Secondary, Route::Both][i % 3])
            .collect();
        let pins: Vec<_> = (0..N).map(|i| vec![101 + i as u64, 909]).collect();
        serde_json::json!({"positions": primary, "sentinel": "preserve me", "screens": {
            "routes": routes, "secondary": secondary, "pinned": pins,
            "primary_id": 101, "secondary_id": 909, "notice_id": 909,
            "layouts": {"101": primary, "18446744073709551615": secondary}
        }})
    }

    fn assert_anchors(value: &Value, count: usize) {
        let anchors: Vec<Anchor> = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(anchors.len(), count);
        for anchor in anchors {
            if let Anchor::Before(widget) | Anchor::After(widget) = anchor {
                assert!(
                    (widget as usize) < count,
                    "{widget:?} in {count}-slot projection"
                );
            }
        }
    }

    #[test]
    fn every_rollback_shape_is_closed_and_all_eleven_slots_round_trip() {
        let cfg = fixture();
        let mut encoded: Value = serde_json::from_slice(&encode(&cfg).unwrap()).unwrap();
        for (suffix, count) in VERSIONS {
            assert_anchors(&encoded[format!("positions{suffix}")], count);
            let screens = &encoded["screens"];
            assert_anchors(&screens[format!("secondary{suffix}")], count);
            assert_eq!(
                screens[format!("routes{suffix}")].as_array().unwrap().len(),
                count
            );
            assert_eq!(
                screens[format!("pinned{suffix}")].as_array().unwrap().len(),
                count
            );
            for anchors in screens[format!("layouts{suffix}")]
                .as_object()
                .unwrap()
                .values()
            {
                assert_anchors(anchors, count);
            }
        }
        restore(&mut encoded);
        assert_eq!(encoded, cfg);
    }

    #[test]
    fn older_readers_can_save_again_without_invalidating_any_settings() {
        for (suffix, count) in VERSIONS[..3].iter().copied() {
            let mut encoded: Value = serde_json::from_slice(&encode(&fixture()).unwrap()).unwrap();
            // An older serde struct discards unknown version fields when it saves.
            encoded["positions"] = encoded[format!("positions{suffix}")].clone();
            assert!(Shape::Anchors.valid(&encoded["positions"], count));
            for field in ["routes", "secondary", "pinned", "layouts"] {
                encoded["screens"][field] = encoded["screens"][format!("{field}{suffix}")].clone();
            }
            for (ext, _) in VERSIONS.into_iter().skip(1) {
                encoded
                    .as_object_mut()
                    .unwrap()
                    .remove(&format!("positions{ext}"));
                for field in ["routes", "secondary", "pinned", "layouts"] {
                    encoded["screens"]
                        .as_object_mut()
                        .unwrap()
                        .remove(&format!("{field}{ext}"));
                }
            }
            restore(&mut encoded);
            let positions = Anchors::deserialize(&encoded["positions"]).unwrap();
            assert_eq!(positions.0[0], Anchor::Left(317));
            assert_eq!(encoded["sentinel"], "preserve me");
            assert!(crate::screens::Screens::deserialize(&encoded["screens"]).is_ok());
            for anchors in encoded["screens"]["layouts"].as_object().unwrap().values() {
                assert!(Anchors::deserialize(anchors).is_ok());
            }
        }
    }

    #[test]
    fn invalid_extensions_fall_back_to_the_latest_valid_projection() {
        let mut encoded: Value = serde_json::from_slice(&encode(&fixture()).unwrap()).unwrap();
        let legacy = encoded["positions_v3"].clone();
        encoded["positions_v4"] = serde_json::json!(vec![
            serde_json::json!({"before": "future_unknown_widget"});
            N
        ]);
        encoded["screens"]["layouts_v4"] = serde_json::json!({"42": []});
        let layouts = encoded["screens"]["layouts_v3"].clone();
        encoded["screens"]["pinned_v4"] = serde_json::json!(["invalid"]);
        let pins = encoded["screens"]["pinned_v3"].clone();
        restore(&mut encoded);
        assert_eq!(encoded["positions"], legacy);
        assert_eq!(encoded["screens"]["layouts"], layouts);
        assert_eq!(encoded["screens"]["pinned"], pins);
        assert!(encoded.get("positions_v4").is_none());
    }
    #[test]
    fn omitted_widget_cycles_never_escape_a_legacy_projection() {
        for (omitted, &hidden) in ALL.iter().enumerate().skip(LEGACY_6) {
            for (peer, &neighbor) in ALL.iter().enumerate() {
                let mut anchors = Anchors::default();
                anchors.0[0] = Anchor::Before(hidden);
                anchors.0[omitted] = Anchor::After(neighbor);
                if peer != 0 {
                    anchors.0[peer] = Anchor::Before(hidden);
                }
                let value = serde_json::to_value(anchors).unwrap();
                for count in [LEGACY_6, LEGACY_7, LEGACY_8] {
                    assert_anchors(&anchors_at(&value, count).unwrap(), count);
                }
            }
        }
    }
}
