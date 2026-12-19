"""Exercise publication boundaries against real, isolated Git indexes."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


PROJECT = Path(__file__).resolve().parents[1]
CHECKER = PROJECT / 'scripts' / 'check_repository.py'


class RepositoryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # Retain fixtures under the ignored task directory for failure diagnosis.
        # The task owner can recycle this directory after verification.
        scratch = PROJECT / '_temp' / 'repository-tests'
        scratch.mkdir(parents=True, exist_ok=True)
        cls.scratch = Path(tempfile.mkdtemp(prefix='run-', dir=scratch))
        cls.template = cls.scratch / 'template'
        cls.template.mkdir()
        cls.env = dict(os.environ, GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL=os.devnull)
        subprocess.run(['git', 'init', '-q', str(cls.template)], env=cls.env, check=True)
        (cls.template / '.gitignore').write_text(
            '.local/\noutput/\nnode_modules/\ntarget/\ndist/\n__pycache__/\n'
            '.env\n.agents/\n.claude/\n.codex/\n/docs/\n**/_temp/\n', encoding='utf-8')
        (cls.template / 'README.md').write_text('Public source\n', encoding='utf-8')
        subprocess.run(['git', '-C', str(cls.template), 'add', '.'], env=cls.env, check=True)

    def setUp(self):
        self.root = self.scratch / self._testMethodName
        shutil.copytree(self.template, self.root)

    def git(self, *args, data=None):
        return subprocess.run(['git', '-C', str(self.root), *args], input=data,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              env=self.env, check=True).stdout

    def stage(self, path, data):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data if isinstance(data, bytes) else data.encode('utf-8'))
        self.git('add', '-f', '--', path)

    def check(self, expected_code=0, message=None):
        result = subprocess.run([sys.executable, '-X', 'utf8', str(CHECKER), '--root', str(self.root)],
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                env=self.env, text=True, encoding='utf-8')
        self.assertEqual(result.returncode, expected_code, result.stdout)
        if message:
            self.assertIn(message, result.stdout)
        return result.stdout

    def test_clean_index(self):
        self.check()

    def test_upstream_sample_path_exception_is_bound_to_exact_bytes(self):
        prefix = '/' + 'home' + '/example/'
        text = '/// ' + prefix + 'demo.txt\n'
        path = 'third_party/demo/example.rs'
        self.stage(path, text)
        self.stage('references/repository-exceptions.json', json.dumps({
            'samplePaths': [{
                'path': path, 'reason': 'Exact upstream example',
                'sha256': hashlib.sha256(text.encode()).hexdigest(),
                'prefixSha256': [hashlib.sha256(prefix.encode()).hexdigest()],
            }]
        }))
        self.check()
        self.stage(path, text + '// changed\n')
        self.check(1, 'machine path')

    def test_worktree_check_preserves_staged_files(self):
        self.git('-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'fixture')
        staged = self.git('ls-files', '--stage')
        (self.root / 'new.txt').write_text('worktree data\n', encoding='utf-8')
        result = subprocess.run([sys.executable, '-X', 'utf8', str(CHECKER), '--root', str(self.root), '--worktree'],
                                capture_output=True, env=self.env, text=True, encoding='utf-8')
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertEqual(self.git('ls-files', '--stage'), staged)

    def test_empty_index(self):
        self.git('rm', '-r', '--cached', '.')
        self.check(1, 'empty index')

    def test_nested_temp_is_rejected_even_when_force_added(self):
        self.stage('a/_temp/private.txt', 'scratch')
        self.check(1, 'local-only')

    def test_negation_after_temp_rule_is_rejected(self):
        self.stage('.gitignore', '**/_temp/\n!a/_temp/private.txt\n')
        self.check(1, 'final rule')

    def test_worktree_ignore_cannot_hide_staged_policy(self):
        (self.root / '.gitignore').write_text('*\n', encoding='utf-8')
        self.check(1, 'worktree differs')

    def test_secret_is_read_from_index_and_redacted(self):
        secret = 'gh' + 'p_' + 'A' * 36
        self.stage('config.txt', secret)
        (self.root / 'config.txt').write_text('clean now', encoding='utf-8')
        output = self.check(1, 'credential')
        self.assertNotIn(secret, output)

    def test_invalid_utf8(self):
        self.stage('source.txt', b'bad\xfftext')
        self.check(1, 'UTF-8')

    def test_invalid_json(self):
        self.stage('config.json', '{broken')
        self.check(1, 'JSON')

    def test_typescript_jsonc_preserves_strings_and_accepts_comments(self):
        self.stage('tsconfig.json', '{/* comment */"url":"https://example.org",// comment\n"strict":true,}')
        self.check()
        self.stage('tsconfig.json', '{"strict": broken}')
        self.check(1, 'JSON')

    def test_bom_is_rejected(self):
        self.stage('source.txt', b'\xef\xbb\xbfhello')
        self.check(1, 'BOM')

    def test_unregistered_binary(self):
        self.stage('sample.png', b'\x89PNG\x00sample')
        self.check(1, 'unregistered binary')

    def test_registered_binary_and_tampered_digest(self):
        data = b'\x89PNG\x00sample'
        self.stage('sample.png', data)
        self.stage('LICENSE', 'Public fixture license\n')
        self.stage('third_party/manifests/assets.json', json.dumps({'binaries': [{
            'path': 'sample.png', 'source': 'https://example.org/sample.png',
            'license': 'MIT', 'licenseFile': 'LICENSE', 'bytes': len(data),
            'sha256': hashlib.sha256(data).hexdigest(), 'reason': 'Public fixture'
        }]}))
        self.check()
        self.stage('sample.png', data + b'changed')
        self.check(1, 'asset mismatch')

    def test_size_limit(self):
        self.stage('large.txt', b'a' * (10 * 1024 * 1024 + 1))
        self.check(1, 'size limit')

    def test_windows_case_conflict(self):
        oid = self.git('hash-object', '-w', '--stdin', data=b'fixture\n').decode().strip()
        self.git('update-index', '--add', '--cacheinfo', f'100644,{oid},readme.md')
        self.check(1, 'case collision')

    def test_windows_reserved_name(self):
        oid = self.git('hash-object', '-w', '--stdin', data=b'fixture\n').decode().strip()
        # Git for Windows protects the filesystem before our checker can run.
        # Populate only the index to exercise a tree created on another OS.
        self.git('-c', 'core.protectNTFS=false', 'update-index', '--add', '--cacheinfo', f'100644,{oid},CON.txt')
        self.check(1, 'Windows path')

    def test_symlink_requires_explicit_contract(self):
        oid = self.git('hash-object', '-w', '--stdin', data=b'README.md').decode().strip()
        self.git('update-index', '--add', '--cacheinfo', f'120000,{oid},link')
        self.check(1, 'symlink')

    def test_unmerged_index(self):
        oid = self.git('hash-object', '-w', '--stdin', data=b'fixture\n').decode().strip()
        self.git('update-index', '--index-info', data=f'100644 {oid} 1\tconflict.txt\n'.encode())
        self.check(1, 'unmerged')

    def test_ignored_file_requires_exact_exception(self):
        self.stage('.gitignore', '*.fixture\n.local/\noutput/\n**/_temp/\n')
        self.stage('public.fixture', 'sample')
        self.check(1, 'tracked but ignored')
        self.stage('references/repository-exceptions.json', json.dumps({
            'ignoredFiles': [{'path': 'public.fixture', 'reason': 'Public text fixture'}]
        }))
        self.check()

    def test_missing_markdown_target(self):
        self.stage('README.md', '[Guide](missing.md)\n')
        self.check(1, 'Markdown target')

    def test_markdown_code_example_is_not_a_link(self):
        self.stage('README.md', '```markdown\n[Example](missing.md)\n```\n')
        self.check()

    def test_machine_path(self):
        self.stage('config.txt', 'C:' + '\\Users\\' + 'private-user\\secret.txt')
        self.check(1, 'machine path')

    def test_manifest_digest_cannot_drift_from_lockfile(self):
        self.stage('Cargo.lock', 'version = 4\n')
        self.stage('third_party/manifests/dependency-baseline.json', json.dumps({
            'files': [{'path': 'Cargo.lock', 'bytes': 12, 'sha256': '0' * 64}]
        }))
        self.check(1, 'source record mismatch')


if __name__ == '__main__':
    unittest.main()
