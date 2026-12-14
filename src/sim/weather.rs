use std::f64::consts::PI;

use crate::astro::units::{METERS_PER_EARTH_RADIUS, SECONDS_PER_HOUR};

const JUPITER_WIND: f64 = 50.0;
const JUPITER_T_EQ: f64 = 110.0;
const JETS_PER_RHINES: f64 = 1.6;
const EARTH_DAY_HOURS: f64 = 23.93;

pub fn jets(t_eq: f64, day_hours: f64, radius: f64) -> f64 {
    let wind = JUPITER_WIND * (JUPITER_T_EQ / t_eq).powi(2);
    let spin = 2.0 * PI / (day_hours * SECONDS_PER_HOUR);
    JETS_PER_RHINES * (spin * radius * METERS_PER_EARTH_RADIUS / wind).sqrt()
}

pub fn cells(day_hours: f64, radius: f64) -> f64 {
    (3.0 * radius * EARTH_DAY_HOURS / day_hours)
        .round()
        .clamp(1.0, 8.0)
}
