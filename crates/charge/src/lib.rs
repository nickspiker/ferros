//! The battery's charging steps (docs/CHARGING.md "Android's algorithm on husky"): which float voltage and which charge current the charger is asked for, from the cell's temperature, its voltage and the current into it.
//!
//! Owner, 2026-12-13: "Ideally we match Androids charging scheme. That's one thing I'm pretty sure engineers got right, loading, charge curves, ratios".
//! The table is Google's for the cell (`google,chg-temp-limits`, `google,chg-cv-limits`, `google,chg-cc-limits`, husky), and the stepping is google_battery's multi-step charging as CHARGING.md reads it.
//! Pure: no bus, no clock, no allocation; the kernel calls [`Msc::step`] once a gauge sample and writes what it answers.
//!
//! Not here, each named in CHARGING.md: the float raised by the IR drop between the charger's and the gauge's reading of the cell, the rows lowered by the cell's cycle count, the direct charger and its currents past the main charger's 4 A, and the thermal budget.

#![no_std]

/// A cell's table: the temperature bands' bounds, the voltage tiers, and the charge current in each band and tier.
pub struct Cell {
    /// The cell's capacity, mAh: what a C is.
    pub capacity_mah: u32,
    /// The bands' bounds, hundredths of a degree C, rising: band `i` is from `temps[i]` up to `temps[i + 1]`; below the first and from the last on nothing charges.
    pub temps: &'static [i32],
    /// The tiers' voltages, mV, rising: tier `j` is charged up to `tiers[j]`.
    pub tiers: &'static [u32],
    /// The charge current in band `i` and tier `j`, hundredths of a C; 0: no charging in that tier, the tier before is the band's last.
    pub cc: &'static [&'static [u32]],
}

/// The Pixel 8 Pro's cell (husky: 4950 mAh; the table in CHARGING.md).
pub const HUSKY: Cell = Cell {
    capacity_mah: 4950,
    temps: &[0, 1000, 2000, 4200, 4600, 4800, 5500],
    tiers: &[4200, 4300, 4350, 4480],
    cc: &[&[50, 30, 0, 0], &[70, 30, 30, 30], &[120, 120, 120, 50], &[100, 100, 100, 50], &[50, 50, 0, 0], &[30, 0, 0, 0]],
};

/// The most the main charger's current field holds, mA (MAX77759 CHG_CNFG_02 CHGCC: G#3C is 4 A).
pub const MAIN_CC_MAX: u32 = 4000;

/// "At the tier": the cell within this of the tier's voltage, mV (`cv-range-accuracy`).
pub const AT_TIER: u32 = 20;
/// Updates in a row with the current under the next tier's before the step to it (`cv-tier-switch-cnt`).
pub const SWITCH_COUNT: u8 = 3;

/// What the charger is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// No charging: the cell is colder or hotter than any band.
    Stop,
    /// Charge at `cc` mA up to a float of `cv` mV.
    Charge { cv: u32, cc: u32 },
}

/// The band `temp` (hundredths of a degree C) falls in; None outside every band.
pub fn band(cell: &Cell, temp: i32) -> Option<usize> {
    (0..cell.temps.len() - 1).find(|&i| cell.temps[i] <= temp && temp < cell.temps[i + 1])
}

/// The charge current of a table entry, mA: hundredths of a C times the capacity, and no more than the main charger's field holds.
/// WHY the smaller of the two: the table goes to 5.94 A, which Android reaches thru the direct charger only; the main charger's register has no code past 4 A, so a larger ask would be a code that means something else. PROOF it binds: husky's 1.2 C and 1.0 C entries (5940 and 4950 mA).
pub fn current(cell: &Cell, centi_c: u32) -> u32 {
    let ma = centi_c * cell.capacity_mah / 100;
    if ma > MAIN_CC_MAX { MAIN_CC_MAX } else { ma }
}

/// The MAX77759's CHGCC code for `ma` (bms max77759_charger.c :1403-1480): 0 off, up to 200 mA code 3, from 4 A code G#3C, else 3 + (I - 200 mA) / 66.67 mA.
pub fn chgcc_code(ma: u32) -> u8 {
    match ma {
        0 => 0,
        1..=200 => 3,
        4000.. => 0x3C,
        _ => (3 + (ma - 200) * 3 / 200) as u8,
    }
}

/// The current a CHGCC code stands for, mA: 133 mA + (code - 2) x 66.67 mA from code 3 up; below it the chip's lowest steps, read as 0.
pub fn chgcc_ma(code: u8) -> u32 {
    if code < 3 { 0 } else { 133 + (code as u32 - 2) * 200 / 3 }
}

/// The stepping's state across updates: the tier being charged to, and how many updates the current has been under the next tier's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Msc {
    tier: Option<usize>,
    under: u8,
}

impl Default for Msc {
    fn default() -> Self {
        Self::new()
    }
}

impl Msc {
    pub const fn new() -> Msc {
        Msc { tier: None, under: 0 }
    }

    /// Start over: the source went away, so the next update picks its tier from the cell's voltage again.
    pub fn reset(&mut self) {
        *self = Msc::new();
    }

    /// The tier being charged to; None before the first update.
    pub fn tier(&self) -> Option<usize> {
        self.tier
    }

    /// One update: the cell at `temp` (hundredths of a degree C) and `vcell` mV with `ma` flowing into it (negative: out of it), the person's cap at `cap` mV.
    /// The cap only ever lowers a float; a tier at or past it is the last.
    pub fn step(&mut self, cell: &Cell, temp: i32, vcell: u32, ma: i32, cap: u32) -> Ask {
        let Some(row) = band(cell, temp).map(|b| cell.cc[b]) else {
            self.under = 0;
            return Ask::Stop;
        };
        // The last tier this band and this cap allow: before the band's first zero, and no further than the first tier that reaches the cap.
        let mut last = 0;
        while last + 1 < row.len() && row[last + 1] != 0 && cell.tiers[last] < cap {
            last += 1;
        }
        // The first update takes the tier the cell's voltage is already in; after it the tier only rises, and comes down only where the band or the cap now ends sooner.
        let from_voltage = (0..last).find(|&j| vcell < cell.tiers[j]).unwrap_or(last);
        let mut tier = match self.tier {
            Some(t) if t <= last => t,
            Some(_) => last,
            None => from_voltage,
        };
        if tier < last {
            let next = current(cell, row[tier + 1]);
            // At the tier's voltage with the current tapered under what the next tier charges at: the next tier, after SWITCH_COUNT updates of it.
            if vcell + AT_TIER >= cell.tiers[tier] && ma >= 0 && (ma as u32) < next {
                self.under += 1;
                if self.under >= SWITCH_COUNT {
                    tier += 1;
                    self.under = 0;
                }
            } else {
                self.under = 0;
            }
        } else {
            self.under = 0;
        }
        self.tier = Some(tier);
        let cv = if cell.tiers[tier] < cap { cell.tiers[tier] } else { cap };
        Ask::Charge { cv, cc: current(cell, row[tier]) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_reads_as_the_document_has_it() {
        assert_eq!(HUSKY.cc.len(), HUSKY.temps.len() - 1);
        assert!(HUSKY.cc.iter().all(|r| r.len() == HUSKY.tiers.len()));
        assert_eq!(band(&HUSKY, -1), None);
        assert_eq!(band(&HUSKY, 0), Some(0));
        assert_eq!(band(&HUSKY, 999), Some(0));
        assert_eq!(band(&HUSKY, 3000), Some(2));
        assert_eq!(band(&HUSKY, 4200), Some(3));
        assert_eq!(band(&HUSKY, 5499), Some(5));
        assert_eq!(band(&HUSKY, 5500), None);
        // 0.5 C, 0.7 C and 0.3 C as the document's amperes; 1.2 C held to the main charger's 4 A.
        assert_eq!(current(&HUSKY, 50), 2475);
        assert_eq!(current(&HUSKY, 70), 3465);
        assert_eq!(current(&HUSKY, 30), 1485);
        assert_eq!(current(&HUSKY, 120), 4000);
    }

    #[test]
    fn the_current_codes_are_the_drivers() {
        assert_eq!(chgcc_code(0), 0);
        assert_eq!(chgcc_code(200), 3);
        assert_eq!(chgcc_code(4000), 0x3C);
        assert_eq!(chgcc_code(5940), 0x3C);
        // The bootloader's G#1D reads 1.933 A, and that current asks for G#1D again.
        assert_eq!(chgcc_ma(0x1D), 1933);
        assert_eq!(chgcc_code(1934), 0x1D);
        // A code never stands for more than was asked, and for no less than one step under it.
        for ma in 201..4000 {
            let got = chgcc_ma(chgcc_code(ma));
            assert!(got <= ma && ma - got <= 67, "{ma} mA as code G#{:X} is {got} mA", chgcc_code(ma));
        }
    }

    #[test]
    fn outside_every_band_nothing_charges() {
        let mut m = Msc::new();
        assert_eq!(m.step(&HUSKY, -10, 3800, 0, 4480), Ask::Stop);
        assert_eq!(m.step(&HUSKY, 5500, 3800, 0, 4480), Ask::Stop);
        assert_eq!(m.step(&HUSKY, 2500, 3800, 0, 4480), Ask::Charge { cv: 4200, cc: 4000 });
    }

    #[test]
    fn a_room_temperature_charge_climbs_the_tiers() {
        let mut m = Msc::new();
        // Low cell: the first tier at the main charger's most.
        assert_eq!(m.step(&HUSKY, 2500, 3700, 3900, 4480), Ask::Charge { cv: 4200, cc: 4000 });
        // At 4.20 V the next tier charges at the same 4 A, so any current under it steps on, after three updates.
        assert_eq!(m.step(&HUSKY, 2500, 4190, 3500, 4480), Ask::Charge { cv: 4200, cc: 4000 });
        assert_eq!(m.step(&HUSKY, 2500, 4190, 3500, 4480), Ask::Charge { cv: 4200, cc: 4000 });
        assert_eq!(m.step(&HUSKY, 2500, 4190, 3500, 4480), Ask::Charge { cv: 4300, cc: 4000 });
        for _ in 0..3 {
            m.step(&HUSKY, 2500, 4295, 3000, 4480);
        }
        assert_eq!(m.tier(), Some(2));
        // The last tier is 0.5 C: the step waits for the current to taper under 2475 mA.
        for _ in 0..8 {
            assert_eq!(m.step(&HUSKY, 2500, 4345, 2600, 4480), Ask::Charge { cv: 4350, cc: 4000 });
        }
        m.step(&HUSKY, 2500, 4345, 2400, 4480);
        m.step(&HUSKY, 2500, 4345, 2400, 4480);
        assert_eq!(m.step(&HUSKY, 2500, 4345, 2400, 4480), Ask::Charge { cv: 4480, cc: 2475 });
        // In the last tier nothing more changes: the charger's own CV and done run.
        assert_eq!(m.step(&HUSKY, 2500, 4480, 100, 4480), Ask::Charge { cv: 4480, cc: 2475 });
    }

    #[test]
    fn a_count_is_broken_by_one_update_that_does_not_hold() {
        let mut m = Msc::new();
        m.step(&HUSKY, 1500, 4190, 1000, 4480);
        m.step(&HUSKY, 1500, 4190, 1000, 4480);
        // The cell sags under the tier (a load came on): the count starts again.
        m.step(&HUSKY, 1500, 4100, 1000, 4480);
        m.step(&HUSKY, 1500, 4190, 1000, 4480);
        assert_eq!(m.step(&HUSKY, 1500, 4190, 1000, 4480), Ask::Charge { cv: 4200, cc: 3465 });
        assert_eq!(m.step(&HUSKY, 1500, 4190, 1000, 4480), Ask::Charge { cv: 4300, cc: 1485 });
        // A cell discharging under load is not a taper.
        let mut m = Msc::new();
        for _ in 0..8 {
            assert_eq!(m.step(&HUSKY, 1500, 4190, -300, 4480), Ask::Charge { cv: 4200, cc: 3465 });
        }
    }

    #[test]
    fn the_cap_only_lowers_and_ends_the_tiers() {
        // The person's 4.00 V: one stage, the first tier's current to the cap, whatever the cell does.
        let mut m = Msc::new();
        for v in [3600, 3990, 4000, 4000, 4000, 4000] {
            assert_eq!(m.step(&HUSKY, 2500, v, 200, 4000), Ask::Charge { cv: 4000, cc: 4000 });
        }
        // 4.32 V: the first two tiers whole, then the third's current up to the cap, and there it stays.
        let mut m = Msc::new();
        for _ in 0..3 {
            m.step(&HUSKY, 2500, 4195, 1000, 4320);
        }
        assert_eq!(m.step(&HUSKY, 2500, 4250, 3000, 4320), Ask::Charge { cv: 4300, cc: 4000 });
        for _ in 0..3 {
            m.step(&HUSKY, 2500, 4295, 1000, 4320);
        }
        for _ in 0..8 {
            assert_eq!(m.step(&HUSKY, 2500, 4320, 100, 4320), Ask::Charge { cv: 4320, cc: 4000 });
        }
        // The cap raised while charging: the tiers go on from where they stood.
        assert_eq!(m.step(&HUSKY, 2500, 4320, 100, 4480), Ask::Charge { cv: 4350, cc: 4000 });
        assert_eq!(m.tier(), Some(2));
        // Lowered again under the tier reached: back to the tier the cap ends at.
        assert_eq!(m.step(&HUSKY, 2500, 4315, 100, 4200), Ask::Charge { cv: 4200, cc: 4000 });
        // Every answer, at any cap and any cell voltage, is at or under the cap and at or under the cell's ceiling.
        for cap in (4000..=4480).step_by(10) {
            let mut m = Msc::new();
            for v in (3000..4600).step_by(7) {
                for temp in [500, 1500, 2500, 4400, 4700, 5000] {
                    if let Ask::Charge { cv, cc } = m.step(&HUSKY, temp, v, 50, cap) {
                        assert!(cv <= cap && cv <= 4480 && cc <= MAIN_CC_MAX && cc > 0);
                    }
                }
            }
        }
    }

    #[test]
    fn a_band_ends_where_its_table_does() {
        // Cold: 0.5 C to 4.20 V, 0.3 C to 4.30 V, and no further though the cap allows it.
        let mut m = Msc::new();
        assert_eq!(m.step(&HUSKY, 500, 3800, 0, 4480), Ask::Charge { cv: 4200, cc: 2475 });
        for _ in 0..3 {
            m.step(&HUSKY, 500, 4195, 1000, 4480);
        }
        for _ in 0..8 {
            assert_eq!(m.step(&HUSKY, 500, 4300, 10, 4480), Ask::Charge { cv: 4300, cc: 1485 });
        }
        // Hot: 0.3 C to 4.20 V only.
        let mut m = Msc::new();
        for _ in 0..8 {
            assert_eq!(m.step(&HUSKY, 5000, 4200, 10, 4480), Ask::Charge { cv: 4200, cc: 1485 });
        }
        // A cell that warmed into a band ending sooner than the tier it had reached comes down to that band's last.
        let mut m = Msc::new();
        for _ in 0..3 {
            m.step(&HUSKY, 2500, 4195, 1000, 4480);
        }
        for _ in 0..3 {
            m.step(&HUSKY, 2500, 4295, 1000, 4480);
        }
        assert_eq!(m.tier(), Some(2));
        assert_eq!(m.step(&HUSKY, 4700, 4340, 100, 4480), Ask::Charge { cv: 4300, cc: 2475 });
        // A first update with the cell already past a tier starts in the tier it is in.
        let mut m = Msc::new();
        assert_eq!(m.step(&HUSKY, 2500, 4320, 500, 4480), Ask::Charge { cv: 4350, cc: 4000 });
    }
}
