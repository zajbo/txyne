# Malý OCR model (zabudovaný v Txyne)

- `det.onnx` – detekce textových řádků, PP-OCRv3 det (PaddleOCR, Apache-2.0), z balíčku RapidOCR (`ch_PP-OCRv3_det_infer.onnx`).
- `rec.onnx` – čtení řádků, PP-OCRv3 latin rec (PaddleOCR, Apache-2.0), z `tobiichioriguchi/latin_PP-OCRv3_mobile_rec_onnx` na Hugging Face.
- `rec_dict.txt` – znakový slovník latinského rozpoznávače (185 znaků, jeden na řádek), z jeho `inference.yml`.

Zná latinku, č, š, ž, á, é, í, ý, ó, ú, ä, ö, ü, ß. Neumí ř, ů, ě, ň, ť, ď.
