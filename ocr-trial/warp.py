"""Pictures of make.py photographed badly (tilted, from the side, curled paper) and the
same pictures straightened in steps, with reference points found in each picture:
  fit1 = the paper's corners -> one projective transform (or none when no paper is found)
  fit2 = + the slant of the lines (one rotation)
  fit3 = + a map of what is left: each text line should be straight and level; its middle
         along the line gives points, the map between them is interpolated and smoothed.
warp.py <folder made by make.py>; adds <name>_<distortion>__<step>.png and truth rows."""
import json, sys
import cv2
import numpy as np
from scipy.interpolate import griddata
from scipy.ndimage import gaussian_filter

d = sys.argv[1]
truth = json.load(open(f"{d}/truth.json", encoding="utf-8"))


def on_table(page):
    """the page on a dark table, with a margin"""
    h, w = page.shape[:2]
    m = int(0.15 * max(h, w))
    out = np.full((h + 2 * m, w + 2 * m, 3), (60, 75, 95), np.uint8)
    out[m:m + h, m:m + w] = page
    return out


def distort(img, how):
    h, w = img.shape[:2]
    if how == "tilt":
        M = cv2.getRotationMatrix2D((w / 2, h / 2), 5, 1)
        return cv2.warpAffine(img, M, (w, h), borderValue=(60, 75, 95))
    if how == "side":
        src = np.float32([[0, 0], [w, 0], [w, h], [0, h]])
        dst = np.float32([[w * .08, h * .06], [w * .95, 0], [w, h], [0, h * .96]])
        return cv2.warpPerspective(img, cv2.getPerspectiveTransform(src, dst), (w, h), borderValue=(60, 75, 95))
    if how == "curl":
        yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
        dy = 0.035 * h * np.sin(np.pi * xx / w) * (0.6 + 0.4 * yy / h)
        dx = 0.01 * w * np.sin(2 * np.pi * yy / h)
        out = cv2.remap(img, xx + dx, yy - dy, cv2.INTER_LINEAR, borderValue=(60, 75, 95))
        M = cv2.getRotationMatrix2D((w / 2, h / 2), 2, 1)
        return cv2.warpAffine(out, M, (w, h), borderValue=(60, 75, 95))


def paper(img):
    """step 1: the four corners of the paper -> upright rectangle; None when not found"""
    g = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
    _, b = cv2.threshold(g, 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)
    cs, _ = cv2.findContours(b, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
    if not cs:
        return None
    c = max(cs, key=cv2.contourArea)
    if cv2.contourArea(c) < 0.2 * g.size:
        return None
    q = cv2.approxPolyDP(c, 0.02 * cv2.arcLength(c, True), True)
    if len(q) != 4:
        return None
    q = q.reshape(4, 2).astype(np.float32)
    s, df = q.sum(1), np.diff(q, axis=1).ravel()
    q = np.float32([q[s.argmin()], q[df.argmin()], q[s.argmax()], q[df.argmax()]])
    W = int(max(np.linalg.norm(q[0] - q[1]), np.linalg.norm(q[3] - q[2])))
    H = int(max(np.linalg.norm(q[0] - q[3]), np.linalg.norm(q[1] - q[2])))
    M = cv2.getPerspectiveTransform(q, np.float32([[0, 0], [W, 0], [W, H], [0, H]]))
    return cv2.warpPerspective(img, M, (W, H), borderValue=(255, 255, 255))


def ink(img):
    g = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
    return (g < min(128, int(np.median(g)) - 40)).astype(np.uint8)


def level(img):
    """step 2: the rotation that makes the rows of ink sharpest (projection profile)"""
    b = ink(img)
    h, w = b.shape
    best = (0, 0)
    for a in np.arange(-8, 8.01, 0.25):
        M = cv2.getRotationMatrix2D((w / 2, h / 2), a, 1)
        p = cv2.warpAffine(b, M, (w, h)).sum(1).astype(np.float64)
        best = max(best, (np.var(p), a))
    if abs(best[1]) < 0.3:
        return img, 0.0
    M = cv2.getRotationMatrix2D((w / 2, h / 2), best[1], 1)
    return cv2.warpAffine(img, M, (w, h), borderValue=(255, 255, 255)), best[1]


def line_points(img):
    """the middle of each text line in slices along it: (x, y found, y wanted)"""
    b = ink(img)
    h, w = b.shape
    # a ruled line is no text line
    rows = b.mean(1) > 0.5
    b[rows] = 0
    k = max(9, w // 40)
    blob = cv2.dilate(b, cv2.getStructuringElement(cv2.MORPH_RECT, (k, 3)))
    n, lab, st, _ = cv2.connectedComponentsWithStats(blob)
    pts = []
    for i in range(1, n):
        x, y, bw, bh, area = st[i]
        if bw < 4 * bh or bh < 6:
            continue
        ys = []
        for s in range(8):
            x0, x1 = x + s * bw // 8, x + (s + 1) * bw // 8
            m = (lab[y:y + bh, x0:x1] == i) & (b[y:y + bh, x0:x1] > 0)
            r = np.where(m.any(1))[0]
            if len(r):
                ys.append(((x0 + x1) / 2, y + (r[0] + r[-1]) / 2))
        if len(ys) >= 4:
            want = np.median([p[1] for p in ys])
            pts += [(px, py, want) for px, py in ys]
    return pts


def wobble(img):
    p = line_points(img)
    return float(np.mean([abs(a[1] - a[2]) for a in p])) if p else 0.0


def mapped(img):
    """step 3: the map of what is left, used only when it makes the lines straighter"""
    p = line_points(img)
    h, w = img.shape[:2]
    if len(p) < 16:
        return img
    P = np.array(p, np.float32)
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    off = P[:, 1] - P[:, 2]  # where the line is minus where it should be
    dy = griddata(P[:, :2], off, (xx, yy), method="linear")
    near = griddata(P[:, :2], off, (xx, yy), method="nearest")
    dy = np.where(np.isnan(dy), near, dy)
    dy = gaussian_filter(dy, sigma=max(h, w) / 60).astype(np.float32)
    out = cv2.remap(img, xx, yy + dy, cv2.INTER_LINEAR, borderValue=(255, 255, 255))
    return out if wobble(out) < 0.8 * wobble(img) else img


log = {}
for name in ("table", "look", "columns", "uneven"):
    page = cv2.imread(f"{d}/{name}__raw.png")
    if name == "look":
        page = cv2.resize(page, None, fx=1.5, fy=1.5, interpolation=cv2.INTER_CUBIC)
    for how in ("tilt", "side", "curl"):
        key = f"{name}_{how}"
        truth[key] = truth[name]
        img = distort(on_table(page), how)
        cv2.imwrite(f"{d}/{key}__0raw.png", img)
        p = paper(img)
        s1 = p if p is not None else img
        cv2.imwrite(f"{d}/{key}__1paper.png", s1)
        s2, a = level(s1)
        if wobble(s2) > wobble(s1):  # the slant made it worse: not used
            s2, a = s1, 0.0
        cv2.imwrite(f"{d}/{key}__2level.png", s2)
        s3 = mapped(s2)
        cv2.imwrite(f"{d}/{key}__3map.png", s3)
        log[key] = {"paper": p is not None, "angle": a, "wobble": [round(wobble(x), 2) for x in (s1, s2, s3)]}
json.dump(truth, open(f"{d}/truth.json", "w", encoding="utf-8"), ensure_ascii=False, indent=1)
json.dump(log, open(f"{d}/warp_log.json", "w"), indent=1)
print(json.dumps(log))
