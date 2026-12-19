"""Record actual Windows dependency licenses without publishing machine-specific paths."""
import hashlib
import json
from pathlib import Path
import shutil
import sys

root=Path(__file__).resolve().parents[1]
metadata=json.loads(Path(sys.argv[1]).read_text(encoding='utf-8-sig'))
packages={p['id']:p for p in metadata['packages']}
nodes={p['id']:p for p in metadata['resolve']['nodes']}
pending=list(metadata['workspace_members']); used=set()
while pending:
    item=pending.pop()
    if item in used:
        continue
    used.add(item)
    pending.extend(d['pkg'] for d in nodes[item]['deps'])
records=[]
for key in sorted(used,key=lambda key:(packages[key]['name'],packages[key]['version'])):
    package=packages[key]
    directory=Path(package['manifest_path']).parent
    candidates=list(directory.glob('LICENSE*'))+list(directory.glob('LICENCE*'))+list(directory.glob('COPYING*'))+list(directory.glob('NOTICE*'))
    if package.get('license_file'):
        candidates.append(directory/package['license_file'])
    if package['name'].startswith('accesskit'):
        candidates.extend((root/'third_party/licenses').glob('AccessKit-*.txt'))
    if package['name']=='freedrive':
        candidates.append(root/'LICENSE')
    files=[]
    destination=root/'.local/dependency-licenses'/f"{package['name']}-{package['version']}"
    destination.mkdir(parents=True,exist_ok=True)
    for path in sorted(set(candidates)):
        if path.is_file():
            shutil.copy2(path,destination/path.name)
            files.append({'file':path.name,'sha256':hashlib.sha256(path.read_bytes()).hexdigest()})
    records.append({'name':package['name'],'version':package['version'],'license':package['license'],
                    'source':package['source'] or ('https://github.com/DEEIX-AI/cpui' if package['name']=='cpui' else 'https://github.com/OUBIGFA/FreeDrive'),
                    'licenseFiles':files})
manifest={'target':'x86_64-pc-windows-msvc','lockSha256':hashlib.sha256((root/'Cargo.lock').read_bytes()).hexdigest(),'packages':records}
(root/'third_party/manifests/native-dependencies.json').write_text(json.dumps(manifest,ensure_ascii=False,indent=2)+'\n',encoding='utf-8')
print(f'Recorded {len(records)} actual Windows dependency packages')
print('Packages without embedded license text:', ', '.join(r['name'] for r in records if not r['licenseFiles']))
