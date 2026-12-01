//! The driver's camera list (docs/CAMERA.md "The endpoint", op 0): a VSF document, a `camera` section per readout, read into a [`Camera`] each. Portable: tested on the host.

/// One readout of one camera, as the driver describes it in its list (a camera with two readouts, the binned init's and the 1:1, is two of these with one `id`).
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    /// The driver's number for it (`OP_OPEN`).
    pub id: u8,
    /// Its name for people ("main", "ultrawide", "front", "tele").
    pub name: String,
    /// 0 faces away from the person holding the device, 1 faces them.
    pub facing: u8,
    /// The whole readout, in samples.
    pub width: u32,
    pub height: u32,
    /// The colour filter: four 2-bit channel codes (0 R, 1 G, 2 B) for the 2 x 2 cell, top left, top right, bottom left, bottom right, from the low bits up.
    pub cfa: u8,
    pub black: u32,
    pub white: u32,
    /// Quarter turns clockwise that bring the readout upright on the panel held in its natural orientation.
    pub rotation: u8,
    /// The sensor's Absolute IDT (its calibration): camera R, G, B above black, each times `sensitivity`, through this matrix (row-major) to linear VSF RGB.
    pub idt: [f32; 9],
    pub sensitivity: [f32; 3],
    pub exposure_min: u64,
    pub exposure_max: u64,
    pub gain_min: u32,
    pub gain_max: u32,
    pub focus_min: u32,
    pub focus_max: u32,
    /// The actuator's code at infinity and at its nearest focus, and that distance in mm, where the driver knows them (from the module's calibration or a sweep; the list's `focus_infinity`, `focus_near`, `focus_near_mm`): either order, the direction the larger says.
    pub focus_infinity: Option<u32>,
    pub focus_near: Option<u32>,
    pub focus_near_mm: Option<u32>,
    /// The optics (the driver's list since 2026-11-17, Android's Camera2 values; 0 from a driver before): the sensor's size and the focal length in mm, the f-number.
    pub sensor_mm: (f32, f32),
    pub focal_mm: f32,
    pub f_number: f32,
    /// The readout (ferros cam-full-res: the list's sections are readouts, a camera's grouped by `id`): its mode block's kind (0 the binned init's; 2 the 1:1 full resolution, `KIND_FULL`), its colour filter's period (2 a Bayer cell, 4 a quad: 2 x 2 same-colour blocks), and its own frame period in ns (0 from a driver before).
    pub mode: u8,
    pub cfa_period: u8,
    pub frame_ns: u64,
    /// The part of the sensor the readout images, in mm (a crop's smaller than the lens's), its diagonal field of view in degrees and its 35 mm equivalent focal length (ferros cam-slits-all); 0 from a driver before.
    pub field_mm: (f32, f32),
    pub fov_diagonal_deg: f32,
    pub focal_equiv_mm: f32,
    /// The readout's line at its own line length, in picoseconds, and its shortest whole frame in lines (the list's `line_ps` and `fll_least`), which a client paces any rate by (ferros_clip `Line::of_ps` takes exactly these two); None from a driver before them.
    pub line_ps: Option<u64>,
    pub fll_least: Option<u64>,
    /// The readout's least slit that streams whole, in rows, and the longest exposure that keeps a slit at its least frame, in ns (the list's `slit_rows_least` and `slit_exposure_most_ns`, ferros 8d090b54).
    pub slit_rows: Option<u16>,
    pub slit_exposure_most_ns: Option<u64>,
    /// The least slit's least frame in lines (the list's `slit_lines_least`), asked for with it.
    pub slit_lines: Option<u16>,
}

/// The list's document, read. A section that misses a field a camera needs is not one an app can show, so it is left out and said on the console (a driver bug, not the person's).
pub fn parse_list(doc: &[u8]) -> Result<Vec<Camera>, String> {
    let d = vsf::container::Document::open(doc).map_err(|e| format!("the camera list is not VSF: {e:?}"))?;
    let mut out = Vec::new();
    for entry in d.entries_named("camera") {
        let s = d.section(entry).map_err(|e| format!("a camera section does not read: {e:?}"))?;
        let floats = |name: &str| -> Option<Vec<f32>> {
            let f = s.get_field(name)?;
            f.values.iter().map(|v| match v {
                vsf::VsfType::f5(x) => Some(*x),
                _ => None,
            }).collect()
        };
        let u = |name: &str| s.uint(name);
        // A one-value float field, 0 when absent.
        let one = |name: &str| floats(name).and_then(|v| v.first().copied()).unwrap_or(0.);
        let cam = (|| {
            let idt: [f32; 9] = floats("idt")?.try_into().ok()?;
            let sensitivity: [f32; 3] = floats("sensitivity")?.try_into().ok()?;
            Some(Camera {
                id: u("id")? as u8,
                name: s.text("name")?.to_string(),
                facing: u("facing")? as u8,
                width: u("width")? as u32,
                height: u("height")? as u32,
                cfa: u("cfa")? as u8,
                black: u("black")? as u32,
                white: u("white")? as u32,
                rotation: u("rotation")? as u8,
                idt,
                sensitivity,
                exposure_min: u("exposure_min")?,
                exposure_max: u("exposure_max")?,
                gain_min: u("gain_min")? as u32,
                gain_max: u("gain_max")? as u32,
                focus_min: u("focus_min")? as u32,
                focus_max: u("focus_max")? as u32,
                focus_infinity: u("focus_infinity").map(|v| v as u32),
                focus_near: u("focus_near").map(|v| v as u32),
                focus_near_mm: u("focus_near_mm").map(|v| v as u32),
                // Optional: a driver from before has none, and an app then shows the optics as unknown.
                sensor_mm: (one("sensor_width_mm"), one("sensor_height_mm")),
                focal_mm: one("focal_mm"),
                f_number: one("f_number"),
                mode: u("mode").unwrap_or(0) as u8,
                cfa_period: u("cfa_period").unwrap_or(2) as u8,
                frame_ns: u("frame_ns").unwrap_or(0),
                field_mm: (one("field_width_mm"), one("field_height_mm")),
                fov_diagonal_deg: one("fov_diagonal_deg"),
                focal_equiv_mm: one("focal_equiv_mm"),
                line_ps: u("line_ps"),
                fll_least: u("fll_least"),
                slit_rows: u("slit_rows_least").map(|v| v as u16),
                slit_exposure_most_ns: u("slit_exposure_most_ns"),
                slit_lines: u("slit_lines_least").map(|v| v as u16),
            })
        })();
        match cam {
            Some(c) => out.push(c),
            None => println!("camera: a camera section lacks a field the list needs; left out"),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::KIND_FULL;
    use vsf::VsfType;

    fn main_camera_doc() -> Vec<u8> {
        camera_doc(&[None, Some((2, 8160, 6144, 4, 41670368))])
    }

    /// A list of the main's readouts: each None the binned one as a driver before cam-full-res lists it (no mode fields), each Some((mode, width, height, cfa_period, frame_ns)) one with them.
    fn camera_doc(readouts: &[Option<(u8, u32, u32, u8, u64)>]) -> Vec<u8> {
        let mut b = vsf::VsfBuilder::new();
        for r in readouts {
            b = b.add_section_direct(main_section(*r));
        }
        b.build().expect("the test list builds")
    }

    fn main_section(readout: Option<(u8, u32, u32, u8, u64)>) -> vsf::file_format::VsfSection {
        let f = |v: &[f32]| v.iter().map(|x| VsfType::f5(*x)).collect::<Vec<_>>();
        let (width, height) = readout.map_or((4080, 3072), |r| (r.1, r.2));
        let mut fields = vec![
            ("id".to_string(), vec![VsfType::u3(0)]),
            ("name".to_string(), vec![VsfType::a(vsf::Ascii::lit("main"))]),
            ("facing".to_string(), vec![VsfType::u3(0)]),
            ("width".to_string(), vec![VsfType::u4(width as u16)]),
            ("height".to_string(), vec![VsfType::u4(height as u16)]),
            ("cfa".to_string(), vec![VsfType::u3(1 | 2 << 2 | 0 << 4 | 1 << 6)]),
            ("black".to_string(), vec![VsfType::u3(64)]),
            ("white".to_string(), vec![VsfType::u4(1023)]),
            ("rotation".to_string(), vec![VsfType::u3(1)]),
            ("idt".to_string(), f(&[1., 0., 0., 0., 1., 0., 0., 0., 1.])),
            ("sensitivity".to_string(), f(&[1., 1., 1.])),
            ("exposure_min".to_string(), vec![VsfType::u5(1 << 16)]),
            ("exposure_max".to_string(), vec![VsfType::u5(1 << 26)]),
            ("gain_min".to_string(), vec![VsfType::u4(1 << 10)]),
            ("gain_max".to_string(), vec![VsfType::u5(1 << 14)]),
            ("focus_min".to_string(), vec![VsfType::u4(1 << 11)]),
            ("focus_max".to_string(), vec![VsfType::u4(0x7800)]),
            ("sensor_width_mm".to_string(), f(&[9.792])),
            ("sensor_height_mm".to_string(), f(&[7.3728])),
            ("focal_mm".to_string(), f(&[6.9])),
            ("f_number".to_string(), f(&[1.68])),
        ];
        if let Some((mode, _, _, period, frame_ns)) = readout {
            // The main's fields (cam-slits-all): the binned readout's and the 1:1's alike, the whole sensor; and the pacing facts.
            fields.push(("field_width_mm".to_string(), f(&[9.792])));
            fields.push(("field_height_mm".to_string(), f(&[7.3728])));
            fields.push(("fov_diagonal_deg".to_string(), f(&[83.22])));
            fields.push(("focal_equiv_mm".to_string(), f(&[24.36])));
            fields.push(("mode".to_string(), vec![VsfType::u3(mode)]));
            fields.push(("cfa_period".to_string(), vec![VsfType::u3(period)]));
            fields.push(("frame_ns".to_string(), vec![VsfType::u6(frame_ns)]));
            fields.push(("line_ps".to_string(), vec![VsfType::u6(3148916)]));
            fields.push(("fll_least".to_string(), vec![VsfType::u4(3200)]));
        }
        let mut s = vsf::file_format::VsfSection::new("camera");
        for (name, values) in fields {
            let mut field = vsf::file_format::VsfField::new(name);
            field.values = values;
            s.fields.push(field);
        }
        s
    }

    #[test]
    fn a_list_reads_back() {
        let cams = parse_list(&main_camera_doc()).unwrap();
        assert_eq!(cams.len(), 2);
        let c = &cams[0];
        assert_eq!((c.id, c.name.as_str(), c.width, c.height, c.black, c.white, c.rotation), (0, "main", 4080, 3072, 64, 1023, 1));
        assert_eq!(c.cfa & 3, 1);
        assert_eq!(c.idt[4], 1.);
        assert_eq!((c.sensor_mm, c.focal_mm, c.f_number), ((9.792, 7.3728), 6.9, 1.68));
        // A driver before cam-full-res lists no mode fields: the binned readout, Bayer, and no pacing facts.
        assert_eq!((c.mode, c.cfa_period, c.frame_ns), (0, 2, 0));
        assert_eq!((c.field_mm, c.fov_diagonal_deg, c.focal_equiv_mm), ((0., 0.), 0., 0.));
        assert_eq!((c.line_ps, c.fll_least), (None, None));
        // The 1:1 readout: the same camera (id, name), its own size, a quad filter, its line and least frame as numbers.
        let full = &cams[1];
        assert_eq!((full.id, full.name.as_str(), full.width, full.height, full.mode, full.cfa_period, full.frame_ns), (0, "main", 8160, 6144, KIND_FULL, 4, 41670368));
        assert_eq!((full.field_mm, full.fov_diagonal_deg, full.focal_equiv_mm), ((9.792, 7.3728), 83.22, 24.36));
        assert_eq!((full.line_ps, full.fll_least), (Some(3148916), Some(3200)));
    }
}
