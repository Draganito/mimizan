"""Small, deterministic checks; no photographs or installed application needed."""

import unittest

import numpy as np

from dust import correct, linear, quant


class DustTest(unittest.TestCase):
    def setUp(self):
        self.radius = 18
        y, x = np.mgrid[-48:49, -48:49] / self.radius
        grain = np.random.default_rng(55).standard_normal(x.shape)
        panel = 0.42 + 0.006 * x - 0.003 * y + 0.003 * grain
        self.clean = panel[..., None] * [0.9, 1, 0.85]
        shadow = np.exp(-0.5 * ((x - 0.09) ** 2 + (y + 0.02) ** 2) / 0.42**2)
        self.raw = self.clean * (1 - 0.06 * shadow[..., None])
        self.outside = np.hypot(x, y) >= 1

    def test_subtle_preserves_ratios_boundary_and_original(self):
        original = self.raw.copy()
        out, method = correct(self.raw, self.radius)
        self.assertEqual(method, "subtle")
        self.assertLess(
            np.linalg.norm(out - self.clean),
            0.2 * np.linalg.norm(original - self.clean),
        )
        np.testing.assert_allclose(out / out[..., :1], original / original[..., :1])
        np.testing.assert_array_equal(out[self.outside], original[self.outside])
        replay, _ = correct(self.raw, self.radius)
        np.testing.assert_array_equal(replay, out)
        np.testing.assert_array_equal(self.raw, original)

    def test_surface_on_weak_transmission_loss(self):
        # Dual mode models the 16-bit sRGB benchmark round trip.
        raw = linear(quant(self.raw) / 65535.0)
        out, method = correct(raw, self.radius, "dual", base=raw)
        self.assertEqual(method, "surface")
        self.assertLess(
            np.linalg.norm(out - self.clean), np.linalg.norm(raw - self.clean)
        )
        np.testing.assert_array_equal(
            quant(out)[self.outside], quant(raw)[self.outside]
        )

    def test_opaque_centre_uses_supplied_repair(self):
        raw = self.clean.copy()
        raw[39:58, 39:58] = 0
        base = np.full_like(raw, 0.4)
        out, method = correct(raw, self.radius, "dual", base=base)
        self.assertEqual(method, "fallback")
        np.testing.assert_array_equal(out, base)
        self.assertFalse(np.shares_memory(out, base))

    def test_requires_finite_samples_and_enough_surround(self):
        with self.assertRaises(ValueError):
            correct(self.raw, 40)
        self.raw[0, 0] = np.nan
        with self.assertRaises(ValueError):
            correct(self.raw, self.radius)


if __name__ == "__main__":
    unittest.main()
