//! A cave biome can win the six-dimensional climate search even at the
//! surface of Mornlea's height map. Only evaluate depth for snowy candidates.

/// The land spline and horizontal squared distances are shared by all heights.
pub(super) struct Profile {
    offset: f32,
    surface: i64,
    shallow: i64,
    dark: i64,
}

impl Profile {
    pub(super) fn new([_, h, c, e, w]: [i32; 5], [_, _, coast, erosion, ridge]: [f32; 5]) -> Self {
        let folded = ((ridge.abs() - 2. / 3.).abs() - 1. / 3.) * -3.;
        let gap = |x: i32, l: i32, r: i32| i64::from(x - x.clamp(l, r)).pow(2);
        let dripstone = gap(c, 8000, 10000);
        let lush = gap(h, 7000, 10000) + gap(c, -10000, 10000);
        let sulfur = gap(c, -1900, 5500) + gap(e, 4500, 10000) + gap(w, -11000, -8500);
        Self {
            offset: land(coast, erosion, folded),
            surface: gap(c, -12000, 10000),
            shallow: dripstone.min(lush).min(sulfur),
            dark: gap(e, -10000, -3750) + gap(c, -10000, 10000),
        }
    }

    /// Compare the nearer surface depth plane with the four cave regions.
    pub(super) fn underground(&self, y: i32) -> bool {
        let vertical = (0.49625 - (y as f32 / 32.) + self.offset) * 10_000.;
        let d = vertical as i64;
        let surface = d.pow(2).min((d - 10000).pow(2)) + self.surface;
        let shallow = (d - d.clamp(2000, 9000)).pow(2) + self.shallow;
        let dark = (d - 11000).pow(2) + self.dark;
        surface > dark.min(shallow)
    }
}

fn spline(x: f32, points: &[(f32, f32, f32)]) -> f32 {
    let i = points.partition_point(|p| p.0 <= x);
    let (a, v, m) = points[i.saturating_sub(1)];
    if i == 0 || i == points.len() {
        return v + (x - a) * m;
    }
    let (b, u, n) = points[i];
    let t = (x - a) / (b - a);
    let left = (b - a) * m - (u - v);
    let right = (u - v) - (b - a) * n;
    v + t * (u - v) + t * (1. - t) * (left + t * (right - left))
}

fn land(c: f32, e: f32, r: f32) -> f32 {
    let shore = region(e, r, 0);
    spline(
        c,
        &[
            (-1.1, 0.044, 0.),
            (-1.02, -0.2222, 0.),
            (-0.51, -0.2222, 0.),
            (-0.44, -0.12, 0.),
            (-0.18, -0.12, 0.),
            (-0.16, shore, 0.),
            (-0.15, shore, 0.),
            (-0.1, region(e, r, 1), 0.),
            (0.25, region(e, r, 2), 0.),
            (1., region(e, r, 3), 0.),
        ],
    )
}

fn region(e: f32, r: f32, zone: usize) -> f32 {
    let valley = [-0.15, -0.1, -0.1, -0.05][zone];
    let peak = [0.05, 0.05, 0.35, 0.5][zone];
    let rise = if zone == 0 { 0. } else { 0.2 * peak };
    let ridge = |bottom, lo, mid, hi, top, side, slope| {
        spline(
            r,
            &[
                (-1., bottom, side),
                (-0.4, lo, slope),
                (0., mid, slope),
                (0.4, hi, 2. * (hi - mid)),
                (1., top, 0.7 * (top - hi)),
            ],
        )
    };
    let steep = ridge(valley - 0.15, peak, peak, peak, peak * 1.2, 0.5, 0.);
    let gentle = ridge(valley, rise * 0.1, rise * 0.3, peak, peak * 1.2, 0.5, rise);
    let flat = if zone == 0 {
        ridge(valley, 0., 0., 0., 0., 0.5, 0.)
    } else {
        ridge(valley, 0.01, 0.01, 0.03, 0.1, 0.5, 0.)
    };
    let low = match zone {
        0 => ridge(-0.02, -0.03, -0.03, 0., 0., 0., 0.),
        3 => ridge(-0.02, 0.01, 0.01, 0.03, 0.1, 0.015, 0.),
        _ => ridge(-0.02, -0.03, -0.03, 0.03, 0.1, 0., 0.),
    };
    if zone < 2 {
        let foothills = spline(
            r,
            &[
                (-1., -0.2222, 0.),
                (-0.75, -0.2222, 0.),
                (-0.65, 0., 0.),
                (0.5954547, 0., 0.),
                (0.6054547, 0., 0.2534563),
                (1., 0.1, 0.2534563),
            ],
        );
        return spline(
            e,
            &[
                (-0.85, 0.69 + (r - 1.) * 0.38940096, 0.),
                (-0.7, 0.64 + (r - 1.) * 0.37788022, 0.),
                (-0.4, foothills, 0.),
                (-0.35, steep, 0.),
                (-0.1, gentle, 0.),
                (0.2, flat, 0.),
                (0.7, low, 0.),
            ],
        );
    }
    let mountain = |top: f32| {
        let slope = 0.23041475 * top + 0.23041475;
        let mid = top - slope;
        spline(
            r,
            &[
                (-1., (mid - slope).max(0.2), 0.),
                (0., mid, slope),
                (1., top, slope),
            ],
        )
    };
    let wind = spline(r, &[(-1., valley, 0.), (-0.4, flat, 0.), (0., 0.17, 0.)]);
    let [a, b, c] = if zone == 2 {
        [1.23, 0.88, 0.7]
    } else {
        [1.5, 1., 1.]
    };
    spline(
        e,
        &[
            (-0.85, mountain(a), 0.),
            (-0.7, mountain(b), 0.),
            (-0.4, mountain(c), 0.),
            (-0.35, steep, 0.),
            (-0.1, gentle, 0.),
            (0.2, flat, 0.),
            (0.4, flat, 0.),
            (0.45, wind, 0.),
            (0.55, wind, 0.),
            (0.58, flat, 0.),
            (0.7, low, 0.),
        ],
    )
}
