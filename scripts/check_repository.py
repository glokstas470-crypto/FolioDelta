#!/usr/bin/env python3
"""Check the repository's local documentation links, media and fixture policy offline."""
from pathlib import Path
import re
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
import sys

root = Path(__file__).resolve().parents[1]
local_links = 0
errors = []
docs = list(root.glob('*.md')) + sorted((root / 'docs').glob('*.md'))
for path in docs:
    body = re.sub(r'(?ms)^\s*```.*?^\s*```[^\n]*$', '', path.read_text(encoding='utf-8'))
    body = re.sub(r'`[^`\n]*`', '', body)
    for match in re.finditer(r'\]\((<?[^()\s>]+>?)(?:\s+"[^"]*")?\)|(?:src|href)=["\']([^"\']+)["\']', body):
        target = (match.group(1) or match.group(2)).strip('<>')
        parts = urlsplit(target)
        if parts.scheme or parts.netloc or not parts.path:
            continue
        local_links += 1
        dest = (path.parent / unquote(parts.path)).resolve()
        if not dest.is_relative_to(root) or not dest.exists():
            errors.append(f'{path.relative_to(root)}: missing or external local path {target!r}')
brand = root / 'docs' / 'brand'
art = list(brand.glob('*.svg'))
if not art: errors.append('no local SVG artwork')
for img in art:
    tree = ET.parse(img)
    if tree.getroot().tag.split('}')[-1] != 'svg': errors.append(f'{img.name}: not SVG')
    for el in tree.iter():
        if el.tag.split('}')[-1] in {'script','foreignObject'}: errors.append(f'{img.name}: unexpected executable/embedded content')
        for attr, value in el.attrib.items():
            if attr.split('}')[-1].lower().startswith('on') or (attr.split('}')[-1] == 'href' and not value.startswith('#')):
                errors.append(f'{img.name}: unexpected event or external reference')
for img in ('reader-home.png','reader-search.png','reader-article.png','brand/social-preview.png'):
    p=root/'docs'/img
    if not p.is_file() or p.read_bytes()[:8] != b'\x89PNG\r\n\x1a\n': errors.append(f'missing PNG: {img}')
for p in (root/'fixtures').glob('*.zim'):
    if p.name not in {'base.zim','update-1.zim','update-2.zim'}:
        errors.append(f'unexpected ZIM fixture {p.name}')
if errors: print('\n'.join(errors), file=sys.stderr); sys.exit(1)
print(f'OK: {len(docs)} Markdown files, {local_links} local references, {len(art)} SVGs, 4 PNG assets.')
