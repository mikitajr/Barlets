//! 0.1.3 discards the whole profile when it sees seven anchors. Keep the
//! original six slots readable during rollback. Newer clients read the full
//! arrays, including any links to Downloads, from the same atomic document.
use crate::layout::{Anchor, Anchors, Widget};
use crate::screens::Route;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const LEGACY: usize = Widget::Downloads as usize;

fn project(v: &mut Value, field: &str, extension: &str) -> serde_json::Result<()> {
    let Some(entries) = v.get(field).and_then(Value::as_array) else {
        return Ok(());
    };
    if entries.len() != crate::layout::N {
        return Ok(());
    }
    let old = if field == "routes" {
        Value::Array(entries[..LEGACY].to_vec())
    } else {
        let anchors = Anchors::deserialize(&v[field])?;
        let mut projected = anchors.0;
        for (i, slot) in projected[..LEGACY].iter_mut().enumerate() {
            if matches!(
                slot,
                Anchor::Before(Widget::Downloads) | Anchor::After(Widget::Downloads)
            ) {
                // Inherit the omitted widget's location unless it points
                // straight back at this slot or at itself.
                *slot = match anchors.0[LEGACY] {
                    Anchor::Before(w) | Anchor::After(w)
                        if w == Widget::Downloads || w as usize == i =>
                    {
                        Anchors::default().0[i]
                    }
                    at => at,
                };
            }
        }
        serde_json::to_value(&projected[..LEGACY])?
    };
    let full = std::mem::replace(&mut v[field], old);
    v[extension] = full;
    Ok(())
}

pub(super) fn encode(cfg: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    let mut value = serde_json::to_value(cfg)?;
    project(&mut value, "positions", "positions_v2")?;
    if let Some(screens) = value.get_mut("screens") {
        project(screens, "routes", "routes_v2")?;
        project(screens, "secondary", "secondary_v2")?;
    }
    serde_json::to_vec(&value)
}

pub(super) fn restore(value: &mut Value) {
    fn prefer<T: serde::de::DeserializeOwned>(v: &mut Value, field: &str, extension: &str) {
        if let Some(full) = v.as_object_mut().and_then(|o| o.remove(extension))
            && full.as_array().is_some_and(|v| v.len() == crate::layout::N)
            && T::deserialize(&full).is_ok()
        {
            v[field] = full;
        }
    }

    prefer::<Anchors>(value, "positions", "positions_v2");
    if let Some(screens) = value.get_mut("screens") {
        prefer::<[Route; crate::layout::N]>(screens, "routes", "routes_v2");
        prefer::<Anchors>(screens, "secondary", "secondary_v2");
    }
}
