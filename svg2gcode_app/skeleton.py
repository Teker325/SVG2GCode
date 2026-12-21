"""Zhang-Suen thinning (port of the handwriting-plotter skill tool)."""

import numpy as np


def thin(mask, max_iter=None):
    """Return a boolean 1-px skeleton of a boolean mask.

    When ``max_iter`` is None (default), iterates until full convergence so
    thick filled shapes are always thinned down to a true 1-px skeleton.
    """
    arr = np.asarray(mask, dtype=bool)
    if not arr.any():
        return np.zeros_like(arr, dtype=bool)

    ys, xs = np.nonzero(arr)
    y0, y1 = int(ys.min()), int(ys.max()) + 1
    x0, x1 = int(xs.min()), int(xs.max()) + 1

    # Работаем внутри плотного bbox с рамкой в 1 пикс., чтобы не гонять пустые поля.
    crop = arr[y0:y1, x0:x1]
    img = np.pad(crop.astype(np.uint8), 1)
    core = img[1:-1, 1:-1]

    changed = True
    it = 0
    limit = max_iter if (max_iter is not None and max_iter > 0) else max(crop.shape) + 2
    while changed and it < limit:
        changed = False
        for step in (0, 1):
            p2 = img[0:-2, 1:-1]
            p3 = img[0:-2, 2:]
            p4 = img[1:-1, 2:]
            p5 = img[2:, 2:]
            p6 = img[2:, 1:-1]
            p7 = img[2:, 0:-2]
            p8 = img[1:-1, 0:-2]
            p9 = img[0:-2, 0:-2]
            b = p2 + p3 + p4 + p5 + p6 + p7 + p8 + p9
            a = (
                ((p2 == 0) & (p3 == 1)).astype(np.uint8)
                + ((p3 == 0) & (p4 == 1))
                + ((p4 == 0) & (p5 == 1))
                + ((p5 == 0) & (p6 == 1))
                + ((p6 == 0) & (p7 == 1))
                + ((p7 == 0) & (p8 == 1))
                + ((p8 == 0) & (p9 == 1))
                + ((p9 == 0) & (p2 == 1))
            )
            if step == 0:
                cond = (p2 * p4 * p6 == 0) & (p4 * p6 * p8 == 0)
            else:
                cond = (p2 * p4 * p8 == 0) & (p2 * p6 * p8 == 0)
            remove = (core == 1) & (b >= 2) & (b <= 6) & (a == 1) & cond
            if remove.any():
                core[remove] = 0
                changed = True
        it += 1

    out = np.zeros_like(arr, dtype=bool)
    out[y0:y1, x0:x1] = core.astype(bool)
    return out
