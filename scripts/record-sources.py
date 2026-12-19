"""Refresh auditable source and asset records after a verified dependency/asset change."""
from pathlib import Path
import hashlib
import json
import re

ROOT=Path(__file__).resolve().parents[1]


def record(path):
    data=(ROOT/path).read_bytes().replace(b'\r\n',b'\n') if Path(path).suffix not in ('.png','.ico','.icns') else (ROOT/path).read_bytes()
    return {'path':path,'bytes':len(data),'sha256':hashlib.sha256(data).hexdigest()}


def write(path,value):
    (ROOT/path).write_text(json.dumps(value,ensure_ascii=False,indent=2)+'\n',encoding='utf-8')


if __name__=='__main__':
    cpui_cargo=(ROOT/'third_party/cpui/Cargo.toml').read_text(encoding='utf-8')
    cpui_match=re.search(r'^version\s*=\s*"([^"]+)"',cpui_cargo,flags=re.M)
    cpui_version=cpui_match.group(1) if cpui_match else '0.1.4'
    binaries=[]
    for path in sorted((ROOT/'assets/brand').iterdir()):
        if path.suffix in ('.png','.ico','.icns'):
            item=record(path.relative_to(ROOT).as_posix())
            item.update(reason='FreeDrive product artwork or reproducibly generated icon',source='assets/brand/logo.png; supplied by the project maintainer',license='LicenseRef-FreeDrive-Brand',licenseFile='assets/brand/NOTICE.txt')
            binaries.append(item)
    write('third_party/manifests/assets.json',{'binaries':binaries})
    source=json.loads((ROOT/'third_party/manifests/sources.json').read_text(encoding='utf-8'))
    source['scope']='FreeDrive native migration and local test build; no public release authorization'
    components=[]
    for item in source['components']:
        name=item['name']
        if name in ('HarmonyOS Sans','OpenList logo'):
            continue
        if name=='NetMount':
            item['consumer']=['native/']
            item['purpose']='Protocol and configuration compatibility baseline, rewritten in native Rust'
            item['patches']='CPUI migration, Rust application services and FreeDrive branding; see Git history from the recorded baseline'
        elif name=='CPUI':
            item['consumer']=['native/','third_party/cpui/']
            item['purpose']='Native CPU-rendered interface'
            item['version']=cpui_version
            item['relationship']='pinned dependency with vendored library patch'
            item['patches']=['third_party/cpui/PATCHES.md']
            item['verification']=f'Cargo.lock pins {cpui_version}; source and patch are tracked'
        else:
            if name=='Rclone':
                version=json.loads((ROOT/'assets/components/integrity.json').read_text(encoding='utf-8'))['rcloneVersion']
                item['versionOrRevision']=version
                item['downloadUrl']=f'https://downloads.rclone.org/{version}/'
            item['consumer']=['native/src/service.rs','assets/components/integrity.json']
            item['relationship']='external component; Rclone and OpenList are verified and copied into the local test bundle; WinFsp remains a separately installed prerequisite'
            item['verification']='assets/components/integrity.json records upstream archive and binary SHA-256; actual Windows binaries verified'
        components.append(item)
    components.extend([
        {'name':'Solar Linear','purpose':'All native interface icons, including widget internals','sourceUrl':'https://github.com/saoudi-h/solar-icons','versionOrRevision':'ab241e1bf578dcfe45b0197aee59bd9a08b5fe68','consumer':['assets/solar-linear/','native/src/icons.rs'],'spdxLicenseId':'CC-BY-4.0 AND MIT','licenseFiles':['third_party/licenses/Solar-MIT.txt','third_party/licenses/Solar-CC-BY-4.0.txt'],'copyrightAndAttribution':'Solar icon artwork by 480 Design; Solar Icons code by Hakim Saoudi; attribution in the About page','patches':'Original Linear SVG geometry retained; runtime color follows the theme'},
        {'name':'FreeDrive brand','purpose':'Product artwork','consumer':['assets/brand/'],'sourceUrl':'assets/brand/logo.png','versionOrRevision':hashlib.sha256((ROOT/'assets/brand/logo.png').read_bytes()).hexdigest(),'spdxLicenseId':'LicenseRef-FreeDrive-Brand','licenseFiles':['assets/brand/NOTICE.txt'],'patches':'Proportional size generation only'},
        {'name':'AccessKit license supplements','purpose':'License texts missing from published crate archives','sourceUrl':'https://github.com/AccessKit/accesskit/tree/6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8','versionOrRevision':'6d0a5fef47a2b4a4395b8689eb6db9d35874f7f8','spdxLicenseId':'Apache-2.0 OR MIT','licenseFiles':['third_party/licenses/AccessKit-Apache-2.0.txt','third_party/licenses/AccessKit-MIT.txt','third_party/licenses/AccessKit-Chromium.txt']},
        {'name':'Inno Setup Chinese translations','purpose':'Windows installer Simplified and Traditional Chinese messages (English uses Inno Setup Default.isl)','sourceUrl':'https://github.com/jrsoftware/issrc','versionOrRevision':'120f38ddd48097cedb6752f0f8137b2786ac74c1','consumer':['scripts/installer/FreeDrive.iss','assets/installer/languages/'],'spdxLicenseId':'LicenseRef-Inno-Setup','licenseFiles':['third_party/licenses/Inno-Setup.txt'],'copyrightAndAttribution':'Copyright (C) 1997-2026 Jordan Russell; Portions Copyright (C) 2000-2026 Martijn Laan; Chinese translations contributed via jrsoftware/issrc','patches':'none'}
    ])
    # Re-running this script replaces generated records rather than accumulating duplicates.
    components={item['name']:item for item in components}
    source['components']=list(components.values())
    paths=['LICENSE','assets/components/integrity.json','assets/brand/NOTICE.txt']
    paths += [p.relative_to(ROOT).as_posix() for p in sorted((ROOT/'third_party/licenses').iterdir()) if p.is_file()]
    paths += [p.relative_to(ROOT).as_posix() for p in sorted((ROOT/'assets/solar-linear').glob('*.svg'))]
    paths += [p.relative_to(ROOT).as_posix() for p in sorted((ROOT/'assets/installer/languages').glob('*.isl'))]
    source['files']=[record(path) for path in paths]
    write('third_party/manifests/sources.json',source)
    write('third_party/manifests/dependency-baseline.json',{'status':'native Cargo workspace; actual Windows licenses in native-dependencies.json','files':[record('Cargo.lock'),record('native/Cargo.toml'),record('third_party/cpui/Cargo.toml')]})
    samples=[]
    pattern=re.compile(r'/(?:Users|home)/[A-Za-z0-9_.-]+/')
    for rel in ['third_party/cpui/src/platform/linux/file_dialog/tests.rs','third_party/cpui/src/ui/text.rs','third_party/cpui/src/ui/widget.rs']:
        item=record(rel)
        item.update(reason='Unmodified upstream example paths, not local machine configuration',prefixSha256=sorted({hashlib.sha256(prefix.encode()).hexdigest() for prefix in pattern.findall((ROOT/rel).read_text(encoding='utf-8'))}))
        samples.append(item)
    write('references/repository-exceptions.json',{'samplePaths':samples})
    print('Recorded native sources, brand assets, Solar Linear and exact upstream sample exceptions')
