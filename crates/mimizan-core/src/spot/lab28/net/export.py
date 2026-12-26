"""Offline conversion of the four frozen Mimizan research checkpoints.

Run with Python, NumPy and CPU PyTorch: python export.py <research-root>
where the root contains grain19/, grain22/ and grain24/. Pass --reference
to also regenerate the test vectors with the research code on PYTHONPATH.
No training data, Python or model loader is needed in Mimizan.
"""

import argparse
import hashlib
from pathlib import Path

import numpy as np
import torch


HERE = Path(__file__).resolve().parent
FROZEN = {
    "grain19/net4000.pt": "0e0367b4537f5190dcaed443895c840a7869c469cdbf313f6a6e70b11a98b47d",
    "grain22/m1-800.pt": "f6537e4ddb93e78308207a2b4526a9479fddf98a35ad3cd59ed10b9654581fd5",
    "grain24/contour0-3000.pt": "1c82f85238c793213b562927a075abf54eb9158c0231fa26698e169052a9904f",
    "grain24/contour2-2000.pt": "24d835bb3d4c8ff4ed782f43bfb1efe1b857e2ac46781b0b9dbafcf3418441a7",
}


def convert(path, digest):
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise ValueError(f"Not the frozen checkpoint: {path}")
    state = torch.load(path, map_location="cpu", weights_only=True)
    data = bytearray()
    # Convolutions in forward order. Each record stores three one-byte
    # dimensions, then biases and unpadded HWIO weights as little-endian f32.
    while state:
        key = next(iter(state))
        weight = state.pop(key).numpy()
        bias = state.pop(key.removesuffix("weight") + "bias").numpy()
        out, inputs, size, width = weight.shape
        assert size == width and size in (1, 3) and bias.shape == (out,)
        data.extend((inputs, out, size))
        data.extend(bias.astype("<f4").tobytes())
        data.extend(weight.transpose(2, 3, 1, 0).astype("<f4").tobytes())
    (HERE / path.with_suffix(".bin").name).write_bytes(data)


def reference(root):
    import contour24
    import eval18
    import field24
    import pixel22

    torch.set_num_threads(1)
    y, x, c = np.indices((97, 97, 3))
    # Non-symmetric textured ramp and an off-centre dark mark. Each of the
    # five candidate repairs retains a different amount of that mark.
    base = 15000 + x * 131 + y * 97 + c * 2023 + (x * 677 + y * 157 * (c + 1)) % 1979
    mark = np.maximum(0, 49 - (x - 50) ** 2 - 2 * (y - 47) ** 2)
    stack = np.uint16([base - mark * k for k in (430, 240, 70, 0, -50)])[None]
    raw, radii = stack[:, 0], [15]
    eval18.lab = root / "grain19"
    pred = eval18.predict(eval18.loadnet(4000), raw, radii)
    net = pixel22.load(root / "grain22/m1-800.pt")
    mixed = pixel22.render(net, stack, radii)
    with (HERE / "reference.bin").open("wb") as f:
        pred[:, 24:73, 24:73].astype("<f4").tofile(f)
        mixed[:, 24:73, 24:73].astype("<u2").tofile(f)
        for name in ("contour0-3000.pt", "contour2-2000.pt"):
            model = contour24.load(root / "grain24" / name)
            field24.predict_field(model, raw).astype("<f4").tofile(f)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--reference", action="store_true")
    args = parser.parse_args()
    for name, digest in FROZEN.items():
        convert(args.root / name, digest)
    if args.reference:
        reference(args.root)
