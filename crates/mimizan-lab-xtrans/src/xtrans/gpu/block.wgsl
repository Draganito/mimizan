    // The block of {SIZE} unknowns from place {START} on, whose factor
    // begins at entry {FIRST}. L·z = y, row by row.
    {
        var at = {FIRST}u;
        for (var i = 0u; i < {SIZE}u; i++) {
            var vr = hr[{START}u + i];
            var vi = hi[{START}u + i];
            for (var k = 0u; k < i; k++) {
                let c = factor[base + (at + k) * p.qw];
                let br = hr[{START}u + k];
                let bi = hi[{START}u + k];
                vr -= c.x * br - c.y * bi;
                vi -= c.x * bi + c.y * br;
            }
            let d = factor[base + (at + i) * p.qw].x;
            hr[{START}u + i] = vr / d;
            hi[{START}u + i] = vi / d;
            at += i + 1u;
        }
        // Lᴴ·x = z, from the last unknown up: each from those after it,
        // down the column of the factor.
        for (var n = {SIZE}u; n > 0u; n--) {
            let i = n - 1u;
            var vr = hr[{START}u + i];
            var vi = hi[{START}u + i];
            for (var m = {SIZE}u; m > n; m--) {
                let k = m - 1u;
                let c = factor[base + ({FIRST}u + k * (k + 1u) / 2u + i) * p.qw];
                let br = hr[{START}u + k];
                let bi = hi[{START}u + k];
                vr -= c.x * br + c.y * bi;
                vi -= c.x * bi - c.y * br;
            }
            let d = factor[base + ({FIRST}u + i * (i + 1u) / 2u + i) * p.qw].x;
            hr[{START}u + i] = vr / d;
            hi[{START}u + i] = vi / d;
        }
    }
