//! The settings' colour by wavelength (owner, 2026-11-28, on the Pro: "most UI elements blend together too much. I like what we did with the deck management" and "I'm also cool with adding some chromaticity and liveliness to the appearance. straight grey is difficult to read"; COMPOSITOR.md "Cards").
//! Every page belongs to a family (the device, people, connections, developer), and each family is one hue: a spectral line (ferros_glow::line), so the hues are chosen as the state glows are, by wavelength, never by an RGB code.
//! A page has three surfaces in its family's hue: the ground (the open circle's), a card one lift lighter, a control one lift above the card.
//! The lightness is the theme's: the ground stands at the photopic luminance of the theme's plane (the page's ground before), and each lift doubles the light (a stop), so the theme switch still sets how light the page is while the family sets its hue.
//! The owner tunes four wavelengths (`DEVICE_NM`, `PEOPLE_NM`, `CONNECTIONS_NM`, `DEVELOPER_NM`) and two lifts (`CARD_LIFT`, `CONTROL_LIFT`).

/// The device's pages (appearance thru about, the deck among them): blue, the deck page's own (its cards were the theme's blue button fill).
pub const DEVICE_NM: f32 = 470.;
/// The people's pages (fleet, people): a warm red-orange.
pub const PEOPLE_NM: f32 = 610.;
/// The connections' pages (connections and each link's): a teal, short of the running glow's 500 nm.
pub const CONNECTIONS_NM: f32 = 490.;
/// The developer's page: amber, beside the development look's orange.
pub const DEVELOPER_NM: f32 = 575.;
/// A card's light over the ground's, in stops (its light doubled this many times).
pub const CARD_LIFT: i32 = 1;
/// A control's light over its card's, in stops.
pub const CONTROL_LIFT: i32 = 1;
/// How much of a surface is the hue and how much E-white (VSF RGB's equal energy) at the same luminance: a half, a tint and not the line itself, which at a ground's darkness would read as a saturated primary.
pub const TINT: f32 = 1. / (1 << 1) as f32;
/// The night theme's index in ferros_sys::theme::THEMES (grey, slate, ember, night): the one theme that keeps its own hue on every family.
pub const NIGHT: usize = 3;

/// A page's family.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Device,
    People,
    Connections,
    Developer,
}

/// The families in the root list's order (the page picker's groups).
pub const FAMILIES: [Family; 4] = [Family::Device, Family::People, Family::Connections, Family::Developer];

impl Family {
    /// The family's wavelength, nm.
    pub fn nm(self) -> f32 {
        match self {
            Family::Device => DEVICE_NM,
            Family::People => PEOPLE_NM,
            Family::Connections => CONNECTIONS_NM,
            Family::Developer => DEVELOPER_NM,
        }
    }
}

/// The family of the page with key `key` (`PAGES`).
pub fn family(key: &str) -> Family {
    match key {
        "fleet" | "people" => Family::People,
        "connections" | "cellular" | "WiFi" | "Bluetooth" | "NFC" | "GPS" | "USB" => Family::Connections,
        "developer" => Family::Developer,
        _ => Family::Device,
    }
}

/// A family's colours in the theme now, as the display ops take them (G#RRGGBB, VSF RGB codes at gamma 2).
#[derive(Clone, Copy)]
pub struct Look {
    /// The open circle's ground.
    pub ground: u32,
    /// A card, `CARD_LIFT` over the ground.
    pub card: u32,
    /// A control on a card (a pill's fill, a card's light edge), `CONTROL_LIFT` over the card.
    pub control: u32,
    /// A pill's light edge, `CONTROL_LIFT` over the control.
    pub rim: u32,
    /// The hue itself (the line's own channels) at the theme's secondary text light: a checkbox's fill and a radio's dot.
    pub accent: u32,
    /// A note's words on a card: half the surfaces' tint at the theme's secondary text light, where the faint text colour would sink into the card (words in the full tint read as the card's own hue and lose it).
    pub note: u32,
}

/// A theme colour's channel (`sh` its shift) as linear light.
fn lin(c: u32, sh: u32) -> f32 {
    let v = (c >> sh & 0xFF) as f32 * (1. / 255.);
    v * v
}

/// A theme colour's photopic luminance (VSF RGB's weights on its light).
pub fn luminance(c: u32) -> f32 {
    ferros_glow::photopic([lin(c, 16), lin(c, 8), lin(c, 0)])
}

/// Linear VSF RGB as codes at gamma 2 (as the display's `state_glow` writes them). Every colour here comes from `ferros_glow::at_luminance`, whose brightest channel is at most full, or a blend of two such, so each code is at most 255.
pub fn code(l: [f32; 3]) -> u32 {
    let c = |v: f32| (libm::sqrtf(v) * 255. + 0.5) as u32;
    c(l[0]) << 16 | c(l[1]) << 8 | c(l[2])
}

/// A theme colour's own hue: its linear channels at a photopic luminance of one, as `hue` gives a wavelength's.
fn hue_of(c: u32) -> [f32; 3] {
    let l = [lin(c, 16), lin(c, 8), lin(c, 0)];
    let y = ferros_glow::photopic(l);
    l.map(|v| v / y)
}

/// A wavelength's own colour: its positive channels (a primary's other channels, the matrix's rounding, at nought as ferros_glow `spec` takes them), at a photopic luminance of one.
pub fn hue(nm: f32) -> [f32; 3] {
    let c = ferros_glow::line(nm);
    // WHY the floor: `ROUNDING`, a primary's other channels are the matrix's rounding, not light.
    let floor = c[0].max(c[1]).max(c[2]) * ferros_glow::ROUNDING;
    let p = c.map(|v| if v > floor { v } else { 0. });
    let y = ferros_glow::photopic(p);
    p.map(|v| v / y)
}

/// Family `f`'s colours in the theme now.
pub fn look(f: Family) -> Look {
    let th = ferros_sys::theme::current();
    // Night keeps its one red: its purpose is a single long wavelength on the eye at night (SETTINGS.md's night theme), and a family's hue would put blue and green back into it; the surfaces still lift by their stops, so the cards and rows separate as on any theme.
    let h = if ferros_sys::theme::index() == NIGHT { hue_of(th.plane) } else { hue(f.nm()) };
    // The tint: `TINT` of the hue and the rest E-white, both at a luminance of one (VSF RGB's weights sum to one), so the tint's luminance is one too.
    let tint = h.map(|v| TINT * v + (1. - TINT));
    let y = luminance(th.plane);
    let at = |stops: i32| code(ferros_glow::at_luminance(tint, y * libm::exp2f(stops as f32)));
    let y2 = luminance(th.text2);
    let soft = h.map(|v| TINT * 0.5 * v + (1. - TINT * 0.5));
    Look {
        ground: at(0),
        card: at(CARD_LIFT),
        control: at(CARD_LIFT + CONTROL_LIFT),
        rim: at(CARD_LIFT + 2 * CONTROL_LIFT),
        accent: code(ferros_glow::at_luminance(h, y2)),
        note: code(ferros_glow::at_luminance(soft, y2)),
    }
}

/// Two colours mixed in linear light, `w` of the way from `a` to `b` (0 to 1): the ground between two pages of different families while the strip turns.
pub fn blend(a: u32, b: u32, w: f32) -> u32 {
    let m = |sh: u32| lin(a, sh) * (1. - w) + lin(b, sh) * w;
    code([m(16), m(8), m(0)])
}

/// A state glow's colour on a page (a kist's card edge while it runs, the 400 nm mark of a right in use): the state's line at the photopic luminance of the theme's ring, times its light, as the display draws the circles' glows (display `state_glow`).
pub fn glow(g: ferros_glow::Glow) -> u32 {
    let th = ferros_sys::theme::current();
    let Some(spec) = ferros_glow::spec(g) else { return th.ring };
    code(ferros_glow::at_luminance(spec.colour, luminance(th.ring)).map(|v| v * ferros_glow::light(g)))
}
