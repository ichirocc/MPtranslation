"""Trial only: the same pictures read by PP-OCRv5 (RapidOCR, ONNX, on the CPU). ppocr_run.py mobile|server <pictures>"""
import sys, json, time
from rapidocr import RapidOCR, OCRVersion, ModelType, LangRec
kind = sys.argv[1]
eng = RapidOCR(params={"Det.ocr_version": OCRVersion.PPOCRV5, "Rec.ocr_version": OCRVersion.PPOCRV5,
                       "Det.model_type": ModelType(kind), "Rec.model_type": ModelType(kind), "Rec.lang_type": LangRec.CH})
for f in sys.argv[2:]:
    t = time.time(); r = eng(f); ms = int((time.time() - t) * 1000)
    boxes = [] if r.boxes is None else [[b.tolist(), t_, float(s)] for b, t_, s in zip(r.boxes, r.txts, r.scores)]
    print(json.dumps({"file": f.split("/")[-1], "ms": ms, "boxes": boxes}, ensure_ascii=False))
