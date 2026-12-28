//! Local order of the built-in stream sources among the installed addons.
//!
//! Built-in Usenet and built-in IPTV have no manifest URL of their own, so their place is kept
//! on this device as the addons listed above them. The same rules as `BuiltInUsenetOrder` apply:
//! a built-in follows the lowest addon above it still installed, and moving one changes no
//! addon order that belongs to the account.
use nuvio_engines::usenet::order;
use std::collections::HashMap;

pub(crate) const USENET_ID: &str = "built-in-usenet";
pub(crate) const IPTV_ID: &str = "built-in-iptv";
pub(crate) const USENET_NAME: &str = "Built-in Usenet";
pub(crate) const IPTV_NAME: &str = "IPTV";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    Addon(String),
    Usenet,
    Iptv,
}

/// The place of one built-in source. `None` keeps it after every addon.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct Place {
    pub above: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct Builtins {
    /// `None` when built-in Usenet is not set up for this profile.
    pub usenet: Option<Place>,
    /// `None` when no Xtream portal is configured for this profile.
    pub iptv: Option<Place>,
    /// Whether IPTV sits before built-in Usenet when both have the same addons above them.
    pub iptv_before_usenet: bool,
}

/// The rows as they are listed: addons in their order, with each configured built-in at its place.
pub(crate) fn rows(addon_urls: &[String], builtins: &Builtins) -> Vec<Row> {
    let mut placed: Vec<(usize, u8, Row)> = Vec::new();
    if let Some(usenet) = &builtins.usenet {
        let at = order::index(addon_urls, usenet.above.as_deref());
        let tie = if builtins.iptv_before_usenet && builtins.iptv.is_some() {
            1
        } else {
            0
        };
        placed.push((at, tie, Row::Usenet));
    }
    if let Some(iptv) = &builtins.iptv {
        let at = order::index(addon_urls, iptv.above.as_deref());
        let tie = if builtins.iptv_before_usenet {
            0
        } else {
            if builtins.usenet.is_some() { 1 } else { 0 }
        };
        placed.push((at, tie, Row::Iptv));
    }
    placed.sort_by_key(|(at, tie, _)| (*at, *tie));
    let mut out = Vec::with_capacity(addon_urls.len() + placed.len());
    for at in 0..=addon_urls.len() {
        out.extend(
            placed
                .iter()
                .filter(|(index, _, _)| *index == at)
                .map(|(_, _, row)| row.clone()),
        );
        if let Some(url) = addon_urls.get(at) {
            out.push(Row::Addon(url.clone()));
        }
    }
    out
}

/// The stream-source order by name, with each configured built-in where its row is listed.
pub(crate) fn source_order(
    addon_names: &[String],
    addon_urls: &[String],
    builtins: &Builtins,
) -> Vec<String> {
    let names: HashMap<&str, &str> = addon_urls
        .iter()
        .zip(addon_names.iter())
        .map(|(url, name)| (url.as_str(), name.as_str()))
        .collect();
    rows(addon_urls, builtins)
        .into_iter()
        .map(|row| match row {
            Row::Addon(url) => names
                .get(url.as_str())
                .map_or(url, |name| (*name).to_owned()),
            Row::Usenet => USENET_NAME.to_owned(),
            Row::Iptv => IPTV_NAME.to_owned(),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Moved {
    pub addon_urls: Vec<String>,
    /// Outer `None` when built-in Usenet is absent; inner value is its new place.
    pub usenet: Option<Option<Vec<String>>>,
    pub iptv: Option<Option<Vec<String>>>,
    pub iptv_before_usenet: bool,
}

fn row_key(row: &Row) -> &str {
    match row {
        Row::Addon(url) => url,
        Row::Usenet => USENET_ID,
        Row::Iptv => IPTV_ID,
    }
}

fn updated_above(
    original: Option<&Vec<String>>,
    derived: Vec<String>,
    all_addons: &[String],
) -> Option<Vec<String>> {
    if original.is_none() && derived == all_addons {
        None
    } else {
        Some(derived)
    }
}

fn addons_before(rows: &[Row], at: usize) -> Vec<String> {
    rows[..at]
        .iter()
        .filter_map(|row| match row {
            Row::Addon(url) => Some(url.clone()),
            _ => None,
        })
        .collect()
}

/// Takes the row `moving` to the place of `onto`, passing every row between them one by one.
/// `moving` and `onto` are an addon URL or [`USENET_ID`] / [`IPTV_ID`]. `None` when one is absent
/// or they are the same row.
pub(crate) fn moved(
    addon_urls: &[String],
    builtins: &Builtins,
    moving: &str,
    onto: &str,
) -> Option<Moved> {
    let mut list = rows(addon_urls, builtins);
    let from = list.iter().position(|row| row_key(row) == moving)?;
    let to = list.iter().position(|row| row_key(row) == onto)?;
    if from == to {
        return None;
    }
    let row = list.remove(from);
    list.insert(to, row);

    let addon_urls: Vec<String> = list
        .iter()
        .filter_map(|row| match row {
            Row::Addon(url) => Some(url.clone()),
            _ => None,
        })
        .collect();

    let usenet = builtins.usenet.as_ref().map(|place| {
        let at = list.iter().position(|row| matches!(row, Row::Usenet));
        let derived = at.map_or_else(Vec::new, |at| addons_before(&list, at));
        updated_above(place.above.as_ref(), derived, &addon_urls)
    });
    let iptv = builtins.iptv.as_ref().map(|place| {
        let at = list.iter().position(|row| matches!(row, Row::Iptv));
        let derived = at.map_or_else(Vec::new, |at| addons_before(&list, at));
        updated_above(place.above.as_ref(), derived, &addon_urls)
    });
    let iptv_before_usenet = match (
        list.iter().position(|row| matches!(row, Row::Iptv)),
        list.iter().position(|row| matches!(row, Row::Usenet)),
    ) {
        (Some(iptv), Some(usenet)) => iptv < usenet,
        _ => builtins.iptv_before_usenet,
    };
    Some(Moved {
        addon_urls,
        usenet,
        iptv,
        iptv_before_usenet,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn only_usenet(above: Option<Vec<String>>) -> Builtins {
        Builtins {
            usenet: Some(Place { above }),
            ..Default::default()
        }
    }

    #[test]
    fn built_ins_follow_the_lowest_addon_above_them() {
        let addons = urls(&["a", "b", "c"]);
        let builtins = Builtins {
            usenet: Some(Place { above: Some(urls(&["a"])) }),
            iptv: Some(Place { above: Some(urls(&["b"])) }),
            iptv_before_usenet: false,
        };
        assert_eq!(
            rows(&addons, &builtins),
            vec![
                Row::Addon("a".into()),
                Row::Usenet,
                Row::Addon("b".into()),
                Row::Iptv,
                Row::Addon("c".into()),
            ]
        );
        assert_eq!(
            source_order(&urls(&["A", "B", "C"]), &addons, &builtins),
            urls(&["A", USENET_NAME, "B", IPTV_NAME, "C"])
        );
    }

    #[test]
    fn tie_order_can_put_iptv_before_usenet() {
        let addons = urls(&["a", "b"]);
        let builtins = Builtins {
            usenet: Some(Place { above: None }),
            iptv: Some(Place { above: None }),
            iptv_before_usenet: true,
        };
        assert_eq!(
            rows(&addons, &builtins),
            vec![
                Row::Addon("a".into()),
                Row::Addon("b".into()),
                Row::Iptv,
                Row::Usenet,
            ]
        );
    }

    #[test]
    fn moving_built_ins_and_addons_keeps_addon_order_where_expected() {
        let addons = urls(&["a", "b", "c"]);
        let builtins = only_usenet(Some(urls(&["a", "b"])));
        let moved_usenet_top = moved(&addons, &builtins, USENET_ID, "a").unwrap();
        assert_eq!(moved_usenet_top.addon_urls, addons);
        assert_eq!(moved_usenet_top.usenet, Some(Some(vec![])));

        let moved_cross = moved(&addons, &builtins, "a", "c").unwrap();
        assert_eq!(moved_cross.addon_urls, urls(&["b", "c", "a"]));
        let place = order::index(
            &moved_cross.addon_urls,
            moved_cross.usenet.as_ref().and_then(|v| v.as_deref()),
        );
        assert_eq!(place, 1);

        let two = Builtins {
            usenet: Some(Place { above: None }),
            iptv: Some(Place { above: None }),
            iptv_before_usenet: false,
        };
        let reversed = moved(&addons, &two, IPTV_ID, USENET_ID).unwrap();
        assert_eq!(reversed.addon_urls, addons);
        assert!(reversed.iptv_before_usenet);
    }
}
