//! What the two panes can show: this program's paths on the left, the
//! rivals on the right, and the mosaic each of them reads.

/// The five, in the order the lens measurement ranked them.
pub(crate) const RIVALS: &[Rival] = &[
    Rival { key: "rcd", label: "RCD", kind: Kind::Bayer("rcd") },
    Rival { key: "lmmse", label: "LMMSE", kind: Kind::Bayer("lmmse") },
    Rival { key: "dcb", label: "DCB", kind: Kind::Bayer("dcb") },
    Rival { key: "amaze", label: "AMaZE", kind: Kind::Bayer("amaze") },
    Rival { key: "dht", label: "DHT", kind: Kind::Dht },
];

/// Markesteijn, the demosaic an X-Trans file is measured against.
const XTRANS_RIVALS: &[Rival] = &[
    Rival { key: "x4", label: "4-pass", kind: Kind::Xtrans("4-pass") },
    Rival { key: "x3", label: "3-pass", kind: Kind::Xtrans("3-pass (best)") },
    Rival { key: "x2", label: "2-pass", kind: Kind::Xtrans("2-pass") },
    Rival { key: "x1", label: "1-pass", kind: Kind::Xtrans("1-pass (medium)") },
];

/// The file of this program's X-Trans demosaic where the graphics card
/// did its first step. It is kept beside the processor's, `xtrans.tif`:
/// *Graphics card* then goes from one to the other without developing
/// either again, and neither is ever shown under the other's name.
pub(crate) const XTRANS_ON_CARD: &str = "xtrans-card";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Algo {
    Separation,
    Amaze,
    Rcd,
    Lmmse,
    Dcb,
    Dht,
    Xtrans,
    /// This program's Markesteijn, three passes. False colour is off.
    Markesteijn3,
    /// This program's Markesteijn, one pass. False colour is off.
    Markesteijn1,
}

pub(crate) const ALGOS: [Algo; 9] = [
    Algo::Separation,
    Algo::Amaze,
    Algo::Rcd,
    Algo::Lmmse,
    Algo::Dcb,
    Algo::Dht,
    Algo::Xtrans,
    Algo::Markesteijn3,
    Algo::Markesteijn1,
];

impl Algo {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Algo::Separation => "Separation",
            Algo::Amaze => "AMaZE",
            Algo::Rcd => "RCD",
            Algo::Lmmse => "LMMSE",
            Algo::Dcb => "DCB",
            Algo::Dht => "DHT",
            Algo::Xtrans => "X-Trans",
            Algo::Markesteijn3 => "3-pass",
            Algo::Markesteijn1 => "1-pass",
        }
    }

    /// The file in the work folder. These names are not the rivals': a
    /// RawTherapee AMaZE already occupies `amaze.tif`.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Algo::Separation => "mimizan",
            Algo::Amaze => "mimizan-amaze",
            Algo::Rcd => "mimizan-rcd",
            Algo::Lmmse => "mimizan-lmmse",
            Algo::Dcb => "mimizan-dcb",
            Algo::Dht => "mimizan-dht",
            Algo::Xtrans => "xtrans",
            Algo::Markesteijn3 => "mk3",
            Algo::Markesteijn1 => "mk1",
        }
    }

    pub(crate) fn caption(self) -> String {
        format!("{} · Mimizan", self.label())
    }

    pub(crate) fn hover(self) -> &'static str {
        match self {
            Algo::Separation => "Mimizan's frequency separation.",
            Algo::Amaze => "Mimizan's AMaZE.",
            Algo::Rcd => "Mimizan's RCD.",
            Algo::Lmmse => "Mimizan's LMMSE.",
            Algo::Dcb => "Mimizan's DCB.",
            Algo::Dht => "Mimizan's DHT.",
            Algo::Xtrans => "Mimizan's X-Trans demosaic.",
            Algo::Markesteijn3 => "Mimizan's Markesteijn, 3-pass. False colour is off, as on the right.",
            Algo::Markesteijn1 => "Mimizan's Markesteijn, 1-pass. False colour is off, as on the right.",
        }
    }

    pub(crate) fn fits(self, sensor: Sensor) -> bool {
        matches!(
            (self, sensor),
            (Algo::Xtrans | Algo::Markesteijn3 | Algo::Markesteijn1, Sensor::Xtrans)
                | (
                    Algo::Separation | Algo::Amaze | Algo::Rcd | Algo::Lmmse | Algo::Dcb | Algo::Dht,
                    Sensor::Bayer
                )
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sensor {
    Bayer,
    Xtrans,
}

impl Sensor {
    pub(crate) fn home(self) -> Algo {
        match self {
            Sensor::Bayer => Algo::Separation,
            Sensor::Xtrans => Algo::Xtrans,
        }
    }

    pub(crate) fn rivals(self) -> &'static [Rival] {
        match self {
            Sensor::Bayer => RIVALS,
            Sensor::Xtrans => XTRANS_RIVALS,
        }
    }
}

pub(crate) struct Rival {
    pub(crate) key: &'static str,
    pub(crate) label: &'static str,
    pub(crate) kind: Kind,
}

pub(crate) enum Kind {
    /// A RawTherapee Bayer demosaic. The name is the profile's method.
    Bayer(&'static str),
    /// A RawTherapee X-Trans demosaic. The name is the profile's method.
    Xtrans(&'static str),
    Dht,
}

impl Rival {
    /// The name drawn on the picture, so a shared algorithm names its program.
    pub(crate) fn caption(&self) -> String {
        match self.kind {
            Kind::Bayer(_) => format!("{} · RawTherapee", self.label),
            Kind::Dht => "DHT · dcraw".into(),
            Kind::Xtrans(_) => format!("{} · Markesteijn", self.label),
        }
    }

    pub(crate) fn hover(&self) -> String {
        match self.kind {
            Kind::Bayer(_) => format!("RawTherapee's {}.", self.label),
            Kind::Dht => "dcraw's DHT.".into(),
            Kind::Xtrans(_) => format!("Markesteijn, {}.", self.label),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_algorithm_reads_the_mosaic_it_was_measured_on() {
        assert!(Algo::Separation.fits(Sensor::Bayer));
        assert!(Algo::Amaze.fits(Sensor::Bayer));
        assert!(Algo::Rcd.fits(Sensor::Bayer));
        assert!(Algo::Lmmse.fits(Sensor::Bayer));
        assert!(Algo::Dcb.fits(Sensor::Bayer));
        assert!(Algo::Dht.fits(Sensor::Bayer));
        assert!(!Algo::Xtrans.fits(Sensor::Bayer));
        assert!(!Algo::Markesteijn3.fits(Sensor::Bayer));
        assert!(!Algo::Markesteijn1.fits(Sensor::Bayer));
        assert!(Algo::Xtrans.fits(Sensor::Xtrans));
        assert!(Algo::Markesteijn3.fits(Sensor::Xtrans));
        assert!(Algo::Markesteijn1.fits(Sensor::Xtrans));
        assert!(!Algo::Separation.fits(Sensor::Xtrans));
        assert!(!Algo::Amaze.fits(Sensor::Xtrans));
        assert!(!Algo::Rcd.fits(Sensor::Xtrans));
        assert!(!Algo::Lmmse.fits(Sensor::Xtrans));
        assert!(!Algo::Dcb.fits(Sensor::Xtrans));
        assert!(!Algo::Dht.fits(Sensor::Xtrans));
        assert_eq!(Sensor::Bayer.home(), Algo::Separation);
        assert_eq!(Sensor::Xtrans.home(), Algo::Xtrans);
        assert_eq!(
            ALGOS.map(|a| a.label()),
            ["Separation", "AMaZE", "RCD", "LMMSE", "DCB", "DHT", "X-Trans", "3-pass", "1-pass"]
        );
        assert_eq!(
            ALGOS.map(|a| a.caption()),
            [
                "Separation · Mimizan",
                "AMaZE · Mimizan",
                "RCD · Mimizan",
                "LMMSE · Mimizan",
                "DCB · Mimizan",
                "DHT · Mimizan",
                "X-Trans · Mimizan",
                "3-pass · Mimizan",
                "1-pass · Mimizan",
            ]
        );
        let right: Vec<_> = RIVALS.iter().map(|r| r.label).collect();
        assert_eq!(right, ["RCD", "LMMSE", "DCB", "AMaZE", "DHT"]);
        assert_eq!(RIVALS[0].caption(), "RCD · RawTherapee");
        assert_eq!(RIVALS[4].caption(), "DHT · dcraw");
        let fuji: Vec<_> = XTRANS_RIVALS.iter().map(|r| r.label).collect();
        assert_eq!(fuji, ["4-pass", "3-pass", "2-pass", "1-pass"]);
        assert_eq!(XTRANS_RIVALS[1].caption(), "3-pass · Markesteijn");
        let mut keys: Vec<&str> = ALGOS.map(|a| a.key()).to_vec();
        keys.push(XTRANS_ON_CARD);
        keys.extend(RIVALS.iter().map(|r| r.key));
        keys.extend(XTRANS_RIVALS.iter().map(|r| r.key));
        let n = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), n, "a Mimizan file and a rival file share a name");
        assert_eq!(Sensor::Xtrans.rivals().len(), 4);
    }
}
