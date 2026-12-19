"""Generate product icons from the user-supplied artwork, without cropping it."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]


def generate(source: Path, destination: Path):
    destination.mkdir(parents=True, exist_ok=True)
    source = source.resolve()
    original = destination / 'logo.png'
    if source != original.resolve():
        shutil.copyfile(source, original)
    with Image.open(original) as image:
        rgba = image.convert('RGBA')
        # Preserve the complete artwork and its existing transparent corners.
        side = max(rgba.size)
        canvas = Image.new('RGBA', (side, side))
        canvas.alpha_composite(rgba, ((side-rgba.width)//2, (side-rgba.height)//2))
        sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256, 512, 1024]
        for size in sizes:
            canvas.resize((size, size), Image.Resampling.LANCZOS).save(destination / f'icon-{size}.png')
        large = canvas.resize((1024, 1024), Image.Resampling.LANCZOS)
        large.save(destination / 'app.ico', sizes=[(s, s) for s in sizes if s <= 256])
        large.save(destination / 'app.icns')
    records = []
    for path in sorted(destination.iterdir()):
        if path.suffix not in ('.png', '.ico', '.icns'):
            continue
        data = path.read_bytes()
        records.append({'path': path.name, 'bytes': len(data), 'sha256': hashlib.sha256(data).hexdigest()})
    (destination / 'manifest.json').write_text(json.dumps({
        'source': 'logo.png', 'sourcePixels': [rgba.width, rgba.height],
        'resampling': 'Lanczos, aspect ratio preserved; sizes above source resolution are upscaled',
        'files': records,
    }, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--source', type=Path, default=ROOT / 'assets/brand/logo.png')
    args = parser.parse_args()
    generate(args.source, ROOT / 'assets/brand')
    print('FreeDrive branding generated and recorded')
