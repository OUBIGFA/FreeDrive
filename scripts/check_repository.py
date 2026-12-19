"""Check the staged publication tree using Git and Python's standard library."""

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import posixpath
import re
import subprocess
import os
import tempfile
from urllib.parse import unquote, urlsplit


MAX_BYTES = 10 * 1024 * 1024
LOCAL_PARTS = {'.local', '_temp', 'output', 'node_modules', 'target', 'dist',
               '__pycache__', '.agents', '.claude', '.codex', '.venv'}
BINARY_SUFFIXES = {'.png', '.jpg', '.jpeg', '.gif', '.ico', '.icns', '.bmp',
                   '.ttf', '.woff', '.woff2', '.zip', '.exe', '.dll', '.pdf'}
DEVICE = re.compile(r'^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)', re.I)
SECRET = re.compile(
    r'-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----|'
    r'\bgh[pousr]_[A-Za-z0-9]{36,}\b|'
    r'\bgithub_pat_[A-Za-z0-9_]{60,}\b|'
    r'\bAKIA[A-Z0-9]{16}\b')
MACHINE = re.compile(r'(?i)\b[A-Z]:[\\/](?:Users|Data|_Free code|_BIGFAFree)[\\/]|'
                     r'/(?:Users|home)/[A-Za-z0-9_.-]+/')


def parse_json(path, data):
    """TypeScript's documented JSONC syntax is limited to its config paths."""
    text = data.decode('utf-8')
    if path in {'tsconfig.json', 'tsconfig.node.json'}:
        # Match strings before comments so URLs and comment-like strings survive.
        text = re.sub(r'"(?:\\.|[^"\\])*"|/\*.*?\*/|//[^\r\n]*',
                      lambda match: match[0] if match[0].startswith('"') else ' ',
                      text, flags=re.S)
        text = re.sub(r'"(?:\\.|[^"\\])*"|,\s*(?=[}\]])',
                      lambda match: match[0] if match[0].startswith('"') else '', text)
    return json.loads(text)


def inspect(root):
    """Return findings without printing any matched credential contents."""
    errors = []

    def fail(path, reason):
        errors.append(f'{path}: {reason}')

    def git(*args, data=None, allowed=(0,)):
        result = subprocess.run(['git', '-C', str(root), *args], input=data,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        if result.returncode not in allowed:
            raise RuntimeError(f'git {args[0]} failed (exit {result.returncode})')
        return result.stdout

    entries = {}
    for row in git('ls-files', '--stage', '-z').split(b'\0'):
        if not row:
            continue
        meta, raw_path = row.split(b'\t', 1)
        mode, oid, stage = meta.decode('ascii').split()
        path = raw_path.decode('utf-8')
        if stage != '0':
            fail(path, 'unmerged index entry')
        else:
            entries[path] = (mode, oid)
    if not entries:
        return ['empty index; stage the intended public files first']

    # One batch avoids a subprocess per source file and keeps all checks on blobs.
    oids = list(dict.fromkeys(oid for mode, oid in entries.values() if mode != '160000'))
    packed = git('cat-file', '--batch', data=('\n'.join(oids) + '\n').encode())
    blobs, offset = {}, 0
    for oid in oids:
        end = packed.index(b'\n', offset)
        header = packed[offset:end].split()
        if len(header) != 3 or header[1] != b'blob':
            raise ValueError('index contains an unreadable blob')
        size = int(header[2])
        blobs[oid] = packed[end + 1:end + 1 + size]
        offset = end + 2 + size
    files = {p: blobs[o] for p, (m, o) in entries.items() if m != '160000'}

    parsed = {}
    for path, data in files.items():
        if path.endswith('.json'):
            try:
                parsed[path] = parse_json(path, data)
            except (UnicodeError, ValueError):
                fail(path, 'invalid UTF-8 JSON')

    exceptions = parsed.get('references/repository-exceptions.json', {})
    assets = parsed.get('third_party/manifests/assets.json', {})
    if not isinstance(exceptions, dict) or not isinstance(assets, dict):
        raise ValueError('exception and asset manifests must be objects')

    def records(document, key):
        result = {}
        for item in document.get(key, []):
            if not isinstance(item, dict) or not item.get('path') or not item.get('reason'):
                raise ValueError(f'{key}: each record needs an exact path and reason')
            path = item['path']
            if path not in files or path in result:
                fail(path, f'{key}: stale or duplicate record')
            result[path] = item
        return result

    ignored_exceptions = records(exceptions, 'ignoredFiles')
    symlinks = records(exceptions, 'symlinks')
    binaries = records(assets, 'binaries')
    sample_paths = records(exceptions, 'samplePaths')
    seen = {}
    for path, (mode, _) in entries.items():
        parts = PurePosixPath(path).parts
        if any(part in LOCAL_PARTS for part in parts) or parts[0] == 'docs':
            fail(path, 'local-only path is tracked')
        if any(DEVICE.match(part) or part.endswith((' ', '.')) or
               re.search(r'[<>:"\\|?*\x00-\x1f]', part) for part in parts):
            fail(path, 'invalid Windows path')
        # Check each prefix so differently cased directories also collide.
        for index in range(1, len(parts) + 1):
            prefix = '/'.join(parts[:index])
            prior = seen.setdefault(prefix.casefold(), prefix)
            if prior != prefix:
                fail(path, 'Windows case collision')
        if mode == '160000':
            fail(path, 'submodules require a reviewed fixed revision contract')
            continue
        data = files[path]
        if mode == '120000':
            item = symlinks.get(path, {})
            target = data.decode('utf-8')
            resolved = posixpath.normpath(posixpath.join(posixpath.dirname(path), target))
            if item.get('target') != target or not item.get('platforms') or resolved not in files:
                fail(path, 'unregistered or invalid symlink')
            continue
        if mode not in {'100644', '100755'}:
            fail(path, 'unsupported index mode')
        if len(data) > MAX_BYTES:
            fail(path, 'size limit exceeded (10 MiB)')
        if b'\0' in data or PurePosixPath(path).suffix.lower() in BINARY_SUFFIXES:
            if path not in binaries:
                fail(path, 'unregistered binary or NUL bytes')
            continue
        if data.startswith(b'\xef\xbb\xbf'):
            fail(path, 'UTF-8 BOM is not allowed')
        try:
            text = data.decode('utf-8')
        except UnicodeError:
            fail(path, 'invalid UTF-8 text')
            continue
        if SECRET.search(text):
            fail(path, 'credential pattern (content redacted)')
        matches = list(MACHINE.finditer(text))
        if matches:
            sample = sample_paths.get(path, {})
            allowed = sample.get('prefixSha256', [])
            if (sample.get('sha256') != hashlib.sha256(data).hexdigest()
                    or any(hashlib.sha256(match[0].encode()).hexdigest() not in allowed for match in matches)):
                fail(path, 'machine path (content redacted)')
        if path.endswith('.md'):
            # Examples inside code fences are not navigable documentation links.
            prose = re.sub(r'(?ms)^\s*(`{3,}|~{3,}).*?^\s*\1[^\n]*$', '', text)
            prose = re.sub(r'`[^`\n]+`', '', prose)
            links = re.findall(r'\]\(<?([^\s)>]+)>?(?:\s+[^)]*)?\)', prose)
            links += re.findall(r'(?:href|src)=["\']([^"\']+)["\']', prose)
            for link in links:
                url = urlsplit(link)
                if url.scheme or url.netloc or not url.path:
                    continue
                target = unquote(url.path)
                resolved = posixpath.normpath(posixpath.join(posixpath.dirname(path), target))
                if target.startswith('/'):
                    resolved = target.lstrip('/')
                if resolved not in entries and not any(p.startswith(resolved.rstrip('/') + '/') for p in entries):
                    fail(path, f'Markdown target not tracked: {resolved}')

    for path, item in binaries.items():
        if path not in files:
            continue
        if not item.get('source') or not item.get('license') or item.get('licenseFile') not in files:
            fail(path, 'asset source and tracked license are required')
        if item.get('bytes') != len(files[path]) or item.get('sha256') != hashlib.sha256(files[path]).hexdigest():
            fail(path, 'asset mismatch (bytes or SHA-256)')

    # Source and dependency records bind claims to the same staged files.
    for manifest in ('third_party/manifests/dependency-baseline.json', 'third_party/manifests/sources.json'):
        document = parsed.get(manifest, {})
        if not isinstance(document, dict):
            raise ValueError(f'{manifest}: expected object')
        for item in document.get('files', []):
            path = item.get('path', '')
            data = files.get(path)
            if data is None or item.get('bytes') != len(data) or item.get('sha256') != hashlib.sha256(data).hexdigest():
                fail(path, 'source record mismatch (bytes or SHA-256)')

    ignore_files = {p: data for p, data in files.items() if PurePosixPath(p).name == '.gitignore'}
    for path, data in ignore_files.items():
        disk = root / path
        if not disk.is_file() or disk.read_bytes().replace(b'\r\n', b'\n') != data.replace(b'\r\n', b'\n'):
            fail(path, 'worktree differs from staged ignore rules')
    rules = [r.strip() for r in files.get('.gitignore', b'').decode('utf-8').splitlines()
             if r.strip() and not r.lstrip().startswith('#')]
    if not rules or rules[-1] != '**/_temp/':
        fail('.gitignore', 'final rule must be **/_temp/')

    probes = ['_temp/probe', 'a/_temp/probe', 'a/b/_temp/c/probe', '.local/probe', 'output/probe']
    requested = list(entries) + probes
    raw = git('-c', 'core.excludesFile=', 'check-ignore', '--no-index', '-v', '-z', '--stdin',
              data=('\0'.join(requested) + '\0').encode('utf-8'), allowed=(0, 1))
    fields = raw.decode('utf-8').split('\0')
    ignored = set()
    for index in range(0, len(fields) - 1, 4):
        source, _, pattern, path = fields[index:index + 4]
        if pattern.startswith('!'):
            continue
        if source not in ignore_files:
            fail(path, 'ignore rule comes from untracked or machine configuration')
        ignored.add(path)
        if path in entries and path not in ignored_exceptions:
            fail(path, 'tracked but ignored')
    for path in probes:
        if path not in ignored:
            fail(path, 'local boundary probe is not ignored')
    return sorted(set(errors))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path.cwd())
    parser.add_argument('--worktree', action='store_true', help='Inspect current files through a temporary index without changing staging')
    args = parser.parse_args()
    try:
        root = args.root.resolve()
        if args.worktree:
            # A disposable index keeps user staging intact while binding every check to one tree.
            with tempfile.TemporaryDirectory() as directory:
                previous = os.environ.get('GIT_INDEX_FILE')
                os.environ['GIT_INDEX_FILE'] = str(Path(directory) / 'index')
                try:
                    subprocess.run(['git','-C',str(root),'read-tree','HEAD'],check=True,capture_output=True)
                    subprocess.run(['git','-C',str(root),'add','-A'],check=True,capture_output=True)
                    findings = inspect(root)
                finally:
                    if previous is None:
                        os.environ.pop('GIT_INDEX_FILE',None)
                    else:
                        os.environ['GIT_INDEX_FILE'] = previous
        else:
            findings = inspect(root)
    except (OSError, RuntimeError, ValueError, TypeError, KeyError) as error:
        print(f'FAIL: {error}')
        return 1
    if findings:
        for finding in findings:
            print(f'FAIL: {finding}')
        return 1
    print('PASS: staged repository boundaries, text, links, assets and source records')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
