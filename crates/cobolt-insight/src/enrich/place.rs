// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `geo.coordinates` (spec 118 T10): the country and the state or province a latitude and a longitude are in, from
//! Natural Earth's outlines (`assets/insight-reference/geo/SOURCES.md`).
//!
//! The outlines are drawn for a scale of 1:10,000,000, so a line may be a kilometer or two from the real border. A point
//! nearer than [`NEAR`] to another country gets no country, and one that near to another subdivision no subdivision: a
//! lookup never answers a guess. A point off the coast, as a port or a small island may be, has the one country whose
//! shore is nearer than [`SHORE`]. A place whose country ISO 3166 does not say has none.

use super::geo::{answer, countries, place_sources, subdivisions, STEPS_PER_DEGREE, UNNAMED};
use super::{column, Provenance};
use crate::flow::{Provider, ProviderColumn};
use crate::formula::Value;
use crate::maps::{Area, Point};
use crate::model::ColumnType;
use std::sync::OnceLock;

/// Not in a page: only a Backend looks a point up, and the Studio, which links the providers too, would carry a megabyte.
const PLACES: &str = if cfg!(target_arch = "wasm32") { "" } else { include_str!("../../../../assets/insight-reference/geo/places.txt") };

/// In degrees of latitude: about two kilometers, and about eleven.
const NEAR: f64 = 0.02;
const SHORE: f64 = 0.1;

const OUTPUTS: [&str; 7] = ["country_code", "country_name", "subdivision_code", "subdivision_name", "region_name", "subregion_name", "time_zone"];

/// What a point in one of these outlines is told.
struct Place {
    /// `BR-SP`, `BR` where the subdivision is not known, [`UNNAMED`] where the country is not.
    code: String,
    rings: Vec<Vec<Point>>,
    /// West, south, east, north.
    around: (f64, f64, f64, f64),
}

impl Place {
    fn country(&self) -> &str {
        self.code.split('-').next().unwrap_or_default()
    }

    /// Whether the point is inside, and how far it is from the outline, in degrees of latitude.
    fn sees(&self, (lon, lat): Point) -> (bool, f64) {
        let wide = lat.to_radians().cos().max(0.01);
        let (mut inside, mut nearest) = (false, f64::MAX);
        for w in self.rings.iter().flat_map(|r| r.windows(2)) {
            let ((x0, y0), (x1, y1)) = (w[0], w[1]);
            if (y0 > lat) != (y1 > lat) && lon < (x1 - x0) * (lat - y0) / (y1 - y0) + x0 {
                inside = !inside;
            }
            let (ax, ay, bx, by) = ((x0 - lon) * wide, y0 - lat, (x1 - lon) * wide, y1 - lat);
            let (dx, dy) = (bx - ax, by - ay);
            let long = dx * dx + dy * dy;
            let t = if long > 0.0 { (-(ax * dx + ay * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
            nearest = nearest.min((ax + t * dx).hypot(ay + t * dy));
        }
        (inside, nearest)
    }
}

/// The places, and those each degree of longitude may be in.
struct Places {
    all: Vec<Place>,
    columns: Vec<Vec<usize>>,
}

fn places() -> &'static Places {
    static PLACE: OnceLock<Places> = OnceLock::new();
    PLACE.get_or_init(|| {
        let area: Area = serde_json::from_str(PLACES.lines().find(|l| !l.starts_with('#')).unwrap_or_default()).expect("the pack's places.txt");
        let outlines = area.outlines().expect("the pack's places.txt");
        let all: Vec<Place> = area
            .regions
            .into_iter()
            .zip(outlines)
            .map(|(r, rings)| {
                let rings: Vec<Vec<Point>> = rings.into_iter().map(|r| r.into_iter().map(|p| (p.0 / STEPS_PER_DEGREE - 180.0, 90.0 - p.1 / STEPS_PER_DEGREE)).collect()).collect();
                let around = rings.iter().flatten().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)));
                Place { code: r.code, rings, around }
            })
            .collect();
        let mut columns = vec![Vec::new(); 360];
        for (i, p) in all.iter().enumerate() {
            // Near a pole a degree of longitude is short: what is around there is in every column.
            let far = SHORE / p.around.1.abs().max(p.around.3.abs()).to_radians().cos().max(0.0003);
            for (d, c) in columns.iter_mut().enumerate() {
                let west = d as f64 - 180.0;
                if p.around.0 - far <= west + 1.0 && p.around.2 + far >= west {
                    c.push(i);
                }
            }
        }
        Places { all, columns }
    })
}

/// The country at a point, and its subdivision's code.
pub fn find(lat: f64, lon: f64) -> Option<(&'static str, Option<&'static str>)> {
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    let of = places();
    let column = ((lon + 180.0).floor() as usize).min(359);
    // Those the point is in or near, the one it is in first.
    let mut near: Vec<(&'static Place, bool, f64)> = of.columns[column]
        .iter()
        .map(|i| &of.all[*i])
        .filter(|p| lat >= p.around.1 - SHORE && lat <= p.around.3 + SHORE)
        .map(|p| (p, p.sees((lon, lat))))
        .filter(|(_, (inside, far))| *inside || *far < SHORE)
        .map(|(p, (inside, far))| (p, inside, far))
        .collect();
    near.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.total_cmp(&b.2)));
    let (here, inside, _) = *near.first()?;
    // Off every shore, another country's may be as near.
    let limit = if inside { NEAR } else { SHORE };
    if here.country() == UNNAMED || near[1..].iter().any(|(p, _, far)| p.country() != here.country() && *far < limit) {
        return None;
    }
    let sure = here.code.contains('-') && !near[1..].iter().any(|(p, _, far)| p.code != here.code && *far < limit);
    Some((here.country(), sure.then_some(here.code.as_str())))
}

/// `geo.coordinates`: where a point is.
pub struct Coordinates;

impl Provider for Coordinates {
    fn name(&self) -> &str {
        "geo.coordinates"
    }
    fn about(&self) -> String {
        "The country and the state or province a latitude and a longitude are in, with the country's UN region and time zone. Within two kilometers of a border it answers nothing.".into()
    }
    fn inputs(&self) -> Vec<(String, ColumnType)> {
        vec![("latitude".into(), ColumnType::Decimal), ("longitude".into(), ColumnType::Decimal)]
    }
    fn outputs(&self) -> Vec<ProviderColumn> {
        OUTPUTS.iter().map(|o| column(o, ColumnType::Text)).collect()
    }
    fn sources(&self) -> Vec<Provenance> {
        place_sources()
    }
    fn lookup(&self, inputs: &[Value]) -> Result<Vec<Value>, String> {
        if PLACES.is_empty() {
            return Err("geo.coordinates runs in the Backend.".into());
        }
        let degrees = |i: usize| match inputs.get(i) {
            Some(Value::Number(n)) => n.to_string().parse::<f64>().ok(),
            Some(Value::Text(t)) => t.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
            _ => None,
        };
        let row = degrees(0).zip(degrees(1)).and_then(|(lat, lon)| find(lat, lon)).and_then(|(country, subdivision)| {
            let c = countries().by_code(country)?;
            let s = subdivision.and_then(|s| subdivisions().by_code(s));
            let part = |i: usize| s.map_or(String::new(), |s| s[i].clone());
            Some([c[0].clone(), c[3].clone(), part(0), part(1), c[10].clone(), c[12].clone(), c[14].clone()])
        });
        Ok(answer(row.as_ref().map(|r| &r[..]), OUTPUTS.len()))
    }
}
