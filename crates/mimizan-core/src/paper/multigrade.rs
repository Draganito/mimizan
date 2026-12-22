//! The characteristic curves of Ilford Multigrade RC Deluxe, grade 00 and
//! grade 5, read from the two charts of the maker's data sheet.
//!
//! The charts are drawings, each 1183 × 828 px: a unit of relative log
//! exposure is 221 px, a unit of density 229 px, a stroke 5 px wide. Where
//! the stroke of a grade runs apart from the others its centre was taken
//! between its two edges, every pixel along it, and a smooth curve that
//! never falls laid through the centres; half of them lie within 0.2 px
//! of it, 95 in 100 within 0.6 px. Where strokes lie on each other the
//! centre is half a stroke from the edge of the band that is the grade's
//! own: grade 00 is the uppermost stroke at the foot of its chart, grade
//! 5 the lowest of its pair at the foot and on the plateau. On the plateau
//! of the first chart grade 00 is under the others; it is taken as the
//! stroke that runs on to the end. Where grade 00 crosses the other
//! grades, near a density of 0.6, the curve is laid between the stroke
//! it comes from and the stroke it leaves by.
//!
//! A table ends at the plateau, the paper's black. From a relative log
//! exposure of about 3.6 the strokes of both charts climb again, by four
//! pixels at the most, and at that same exposure whatever the grade, though
//! grade 3 has reached its shoulder at 2.6 and grade 5 at 2.9. That is no
//! part of an emulsion's curve. Grade 5 ends where its stroke is level,
//! grade 00 where it runs into the level strokes of the harder grades.
//!
//! The numbers are the drawing's, not a measurement of the paper: a pixel
//! is 0.0045 of log exposure and 0.0044 of density.
//!
//! Written by `multigrade-rc-deluxe/tabelle.py` from the digitised curves;
//! not to be edited by hand.

/// One curve of a chart.
pub(super) struct Chart {
    /// Relative log exposure of the first entry, as the chart counts it.
    pub start: f64,
    /// Log exposure from one entry to the next.
    pub step: f64,
    /// Density of the line before its foot: the paper's base and fog.
    pub base: f64,
    /// Density at each step, the base included. The first entry is where
    /// the stroke stands a hundredth of the way to its top, clear of the
    /// base line; the last is the plateau.
    pub density: &'static [f64],
}

/// Grade 00, the softest: the first chart, from 1.62 to 3.66.
#[rustfmt::skip]
pub(super) const GRADE_00: Chart = Chart {
    start: 1.62,
    step: 0.02,
    base: 0.0605,
    density: &[
        0.0880, 0.0976, 0.1092, 0.1228, 0.1380, 0.1544, 0.1719, 0.1902,
        0.2095, 0.2301, 0.2523, 0.2760, 0.3007, 0.3258, 0.3506, 0.3751,
        0.3995, 0.4244, 0.4500, 0.4756, 0.4997, 0.5225, 0.5451, 0.5681,
        0.5909, 0.6131, 0.6351, 0.6576, 0.6806, 0.7036, 0.7261, 0.7482,
        0.7703, 0.7928, 0.8155, 0.8383, 0.8609, 0.8835, 0.9060, 0.9285,
        0.9512, 0.9736, 0.9958, 1.0181, 1.0412, 1.0651, 1.0891, 1.1130,
        1.1370, 1.1615, 1.1862, 1.2108, 1.2353, 1.2599, 1.2845, 1.3091,
        1.3341, 1.3599, 1.3863, 1.4131, 1.4396, 1.4655, 1.4904, 1.5146,
        1.5390, 1.5635, 1.5878, 1.6119, 1.6361, 1.6605, 1.6842, 1.7066,
        1.7279, 1.7490, 1.7701, 1.7911, 1.8112, 1.8303, 1.8484, 1.8654,
        1.8818, 1.8976, 1.9131, 1.9279, 1.9419, 1.9550, 1.9671, 1.9782,
        1.9885, 1.9981, 2.0073, 2.0162, 2.0250, 2.0335, 2.0418, 2.0495,
        2.0566, 2.0629, 2.0683, 2.0727, 2.0760, 2.0784, 2.0799,
    ],
};

/// Grade 5, the hardest: the second chart, from 2.12 to 3.42.
#[rustfmt::skip]
pub(super) const GRADE_5: Chart = Chart {
    start: 2.12,
    step: 0.02,
    base: 0.0590,
    density: &[
        0.0820, 0.0917, 0.1053, 0.1241, 0.1497, 0.1830, 0.2238, 0.2719,
        0.3272, 0.3896, 0.4597, 0.5365, 0.6186, 0.7077, 0.7980, 0.8905,
        0.9910, 1.0939, 1.1919, 1.2940, 1.3945, 1.4877, 1.5803, 1.6602,
        1.7276, 1.7868, 1.8370, 1.8797, 1.9153, 1.9441, 1.9671, 1.9853,
        1.9997, 2.0112, 2.0203, 2.0277, 2.0335, 2.0384, 2.0424, 2.0458,
        2.0488, 2.0515, 2.0538, 2.0560, 2.0578, 2.0594, 2.0608, 2.0620,
        2.0631, 2.0640, 2.0648, 2.0655, 2.0662, 2.0667, 2.0673, 2.0678,
        2.0683, 2.0687, 2.0691, 2.0694, 2.0697, 2.0699, 2.0701, 2.0702,
        2.0703, 2.0704,
    ],
};
