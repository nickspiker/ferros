// The canvas is the device from the front: the glass, and the body's rim round it (`inset` pixels along the straight edges), with nothing outside the body's curve, where the page shows.
// The glass's compose: one pass over its pixels, front to back: the front (the glass's trim, the helm, the console and the drawer), every circle under what is already there, then the ground (the person's wallpaper behind the deck, or the attest screen whole), the field last, then the one step back to light for the browser's sRGB canvas.
// A pixel is ferros's α + darkness (G2t16): four counts of 65536ths, α and each channel's premultiplied darkness of a VSF RGB gamma2tanh code.

struct Circle {
    // The centre and radius on the canvas, pixels.
    centre: vec2f,
    radius: f32,
    // Texels of the square a canvas pixel: 1 at rest, other while the circle eases to a new size.
    scale: f32,
    // The square's first texel in the atlas, and its side.
    origin: vec2f,
    side: f32,
    pad: f32,
}

struct Deck {
    // The field under every circle: darkness of blue, green, red, then α, the atlas's lane order.
    field: vec4f,
    count: u32,
    // The share of its light the panel gives: 1 at its brightest, less as the person turns the brightness down.
    dim: f32,
    // The glass's first pixel on the canvas, across and down: the rim's width.
    inset: f32,
    // The plane's turn, (cos, sin): every face is turned by it about its circle's centre.
    turn: vec2f,
}

@group(0) @binding(0) var<uniform> deck: Deck;
@group(0) @binding(1) var<storage, read> circles: array<Circle>;
@group(0) @binding(2) var atlas: texture_2d<u32>;
// The ground: the canvas's own size, a texel a pixel, empty (α 0) where nothing is drawn yet.
@group(0) @binding(3) var ground: texture_2d<u32>;
// The front: the canvas's own size too, empty where the system draws nothing in front of the deck.
@group(0) @binding(4) var front: texture_2d<u32>;
// The body: the canvas's own size, its rubber and hairline inside its curve and empty outside.
@group(0) @binding(5) var body: texture_2d<u32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    // One triangle over the whole canvas.
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2. - 1., 0., 1.);
}

// ferros_puck::draw::edge: coverage from a signed distance in pixels, smoothstep across the pixel on the rim, slope 0 at both joins.
fn edge(d: f32) -> f32 {
    let t = 0.5 - d;
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    return t * t * (3. - 2. * t);
}

fn texel(at: vec2f) -> vec4f {
    return vec4f(textureLoad(atlas, vec2i(at), 0));
}

// The circle's square at canvas pixel `p`, between its four nearest texels.
// A read past the square's side lands in its gutter (deck.rs GUTTER), which is empty: no address is limited here.
fn square(k: Circle, p: vec2f) -> vec4f {
    // The pixel in the face's own frame: the plane's turn taken back out.
    let d = p - k.centre;
    let e = vec2f(deck.turn.x * d.x + deck.turn.y * d.y, deck.turn.x * d.y - deck.turn.y * d.x);
    let s = e * k.scale + k.side * 0.5 - 0.5;
    let f = floor(s);
    let t = s - f;
    let q = k.origin + f;
    let top = texel(q) * (1. - t.x) + texel(q + vec2f(1., 0.)) * t.x;
    let low = texel(q + vec2f(0., 1.)) * (1. - t.x) + texel(q + vec2f(1., 1.)) * t.x;
    return top * (1. - t.y) + low * t.y;
}

// The sRGB transfer, for the canvas.
fn oetf(v: f32) -> f32 {
    if v <= 0.0031308 {
        return 12.92 * v;
    }
    return 1.055 * pow(v, 1. / 2.4) - 0.055;
}

@fragment
fn fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    // The body's layer says which pixels are the glass's (its mark there: no opacity under darkness, which no pixel has) and is the body's own everywhere else: along the rim, and in the canvas's corners outside the glass's curve.
    // A body pixel is its colour by itself (each lane's light over the pixel's own opacity), back to light and to sRGB as the glass's is below, then held to its opacity, which the canvas takes multiplied in; outside the body's curve it is nothing, and the page shows.
    let p = at.xy - vec2f(deck.inset);
    let b = vec4f(textureLoad(body, vec2i(at.xy), 0));
    if b.w > 0. || b.x == 0. {
        if b.w == 0. {
            return vec4f(0.);
        }
        let own = atanh((vec3f(b.w) - b.zyx) / b.w * (65535. / 65536.));
        let lit = mat3x3f(2.0357785, -0.22416154, -0.013291905, -0.82268447, 1.2170213, -0.07314528, -0.008118144, -0.044580925, 0.9950618) * (own * own);
        let a = b.w * (1. / 65535.);
        return vec4f(oetf(lit.x) * a, oetf(lit.y) * a, oetf(lit.z) * a, a);
    }
    // Front to back: each layer lands in the room the α so far leaves (`under`: d + s · (65536 − α) / 65536, every lane alike), and an opaque pixel ends the walk.
    // The front goes into the empty accumulator first: what is in front of everything is composed before everything.
    var acc = vec4f(textureLoad(front, vec2i(p), 0));
    for (var i = 0u; i < deck.count; i++) {
        if acc.w >= 65535. {
            break;
        }
        let k = circles[i];
        let cover = edge(distance(p, k.centre) - k.radius);
        if cover > 0. {
            acc += square(k, p) * cover * ((65536. - acc.w) * (1. / 65536.));
            if acc.w >= 65535. {
                break;
            }
        }
    }
    // The ground under the circles, and the field under a ground not drawn yet: the same `under`, and an opaque ground leaves the field no room.
    if acc.w < 65535. {
        acc += vec4f(textureLoad(ground, vec2i(p), 0)) * ((65536. - acc.w) * (1. / 65536.));
    }
    acc += deck.field * ((65536. - acc.w) * (1. / 65536.));
    // The panel boundary: light over black is α − darkness, a gamma2tanh code; its light is atanh(code)² (vsf's linearize_gamma2tanh).
    let code = (vec3f(acc.w) - acc.zyx) * (1. / 65536.);
    let root = atanh(code);
    // The brightness is the panel's, not the picture's: on the device it sets the white's luminance (payloads/display panel.rs `brightness_f`), which a page cannot, so here the light itself is scaled by the same share.
    let light = root * root * deck.dim;
    // VSF RGB to linear sRGB, vsf's VSF_RGB2SRGB (column-major).
    let m = mat3x3f(2.0357785, -0.22416154, -0.013291905, -0.82268447, 1.2170213, -0.07314528, -0.008118144, -0.044580925, 0.9950618);
    var c = m * light;
    // vsf's scale_to_gamut: a colour above white is brought in whole, its hue kept.
    let top = max(c.x, max(c.y, c.z));
    if top > 1. {
        c = c / top;
    }
    return vec4f(oetf(c.x), oetf(c.y), oetf(c.z), 1.);
}
