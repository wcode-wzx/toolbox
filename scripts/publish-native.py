#!/usr/bin/env python3
"""Publish a locally staged release set. Refuse to replace any existing asset."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
os.chdir(ROOT)
TARGET = Path(os.getenv('CARGO_TARGET_DIR', ROOT / 'target')).resolve()
DIST = TARGET / 'release-dist'
REPO = 'wcode-wzx/toolbox'
SIGNER = TARGET / 'release/toolbox-updater'


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def check(condition, message):
    if not condition:
        raise SystemExit(message)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def download(url, path):
    run('curl', '-q', '-fsSL', '--proto', '=https', '--proto-redir', '=https',
        '--max-time', '150', '--retry', '3', '--retry-all-errors', '-o', path, url)


def check_tip(sha):
    check(output('git', 'rev-parse', 'HEAD') == sha, '构建后提交已变更')
    check(not output('git', 'status', '--porcelain'), '请从已提交的干净目录发布')
    check(output('gh', 'api', f'repos/{REPO}/commits/main', '--jq', '.sha') == sha,
          '远端 main 已变更，请重新构建')


def verify_asset(component, folder, file):
    run(SIGNER, 'verify', 'stable', folder, component, file)


def probe(path, component, version):
    # Only run validated binaries. Never inherit the operator's profiles.
    run('codesign', '--verify', '--strict', path)
    with tempfile.TemporaryDirectory() as home:
        env = {'PATH': '/usr/bin:/bin', 'HOME': home, 'TMPDIR': home}
        result = subprocess.run([path, '--probe'], input='{"seq":1,"command":"ping","args":null}\n',
                                env=env, text=True, capture_output=True, check=True, timeout=15)
        frames = [json.loads(line) for line in result.stdout.splitlines()]
        check(frames[0]['type'] == 'ready' and frames[0]['id'] == component
              and frames[0]['version'] == version and frames[0]['api'] == 1,
              '插件握手身份或版本不匹配')
        check(any(f.get('seq') == 1 and f.get('result') == {'Ok': None} for f in frames),
              '插件握手失败')


def main(mode):
    check(mode in ('--check', '--publish', '--verify'), '选择 --check、--publish 或 --verify')
    sha = (DIST / 'commit').read_text().strip()
    folder = DIST / 'updates/v1'
    check((folder / 'public.key').read_bytes() == Path('updates/public.key').read_bytes(), '未知公钥')
    items = [line.split() for line in (DIST / 'releases').read_text().splitlines()]
    check(items and len(set(k for k, _ in items)) == len(items), '发布清单重复或为空')
    records = json.loads((folder / 'stable.json').read_text())['feed']['artifacts']
    files = {}
    for component, tag in items:
        entry = next(r for r in records if r['id'] == component and r['target'] == 'macos-aarch64')
        check(re.fullmatch(r'(?:[a-z]+-)?v[0-9]+\.[0-9]+\.[0-9]+', tag), '标签格式无效')
        check(tag == ('' if component == 'toolbox' else component + '-') + 'v' + entry['version'], '版本不匹配')
        directory = DIST / tag
        file = directory / entry['name']
        verify_asset(component, folder, file)
        files[tag] = [file, directory / 'SHA256SUMS']
        if component == 'toolbox':
            verify_asset(component, DIST / 'updates', file)
            files[tag].append(directory / ('Toolbox-' + entry['version'] + '-macOS-arm64.zip'))
            with tempfile.TemporaryDirectory() as temp:
                run('ditto', '-x', '-k', files[tag][-1], temp)
                app = Path(temp) / 'Toolbox.app'
                run('codesign', '--verify', '--deep', '--strict', app)
                for key in ['proxygo', 'cache', 'health', 'frameport', 'codex', 'keyshare']:
                    version = json.loads(Path('registry/official', key + '.json').read_text())['version']
                    probe(app / 'Contents/MacOS' / ('plugin-' + key), key, version)
        else:
            probe(file, component, entry['version'])
        run('shasum', '-a', '256', '-c', 'SHA256SUMS', cwd=directory)
        check(set(directory.iterdir()) == set(files[tag]), '资产列表与签名清单不符')
    if mode == '--check':
        return
    if mode == '--publish':
        check_tip(sha)
        current = json.loads(output('gh', 'release', 'list', '-R', REPO, '--limit', '500',
                                    '--json', 'tagName,isDraft'))
        pending = []
        for component, tag in items:
            old = next((r for r in current if r['tagName'] == tag), None)
            if old is None:
                check(not output('git', 'ls-remote', 'origin', 'refs/tags/' + tag), '标签已存在')
                run('gh', 'release', 'create', tag, '-R', REPO, '--draft', '--target', sha,
                    '--title', (DIST / (tag + '.title')).read_text().strip(),
                    '--notes-file', DIST / (tag + '.md'), *files[tag])
            release = json.loads(output('gh', 'release', 'view', tag, '-R', REPO,
                                        '--json', 'assets,targetCommitish,isDraft'))
            check(release['targetCommitish'] == sha, '发布目标提交不同')
            assets = {asset['name']: asset['digest'] for asset in release['assets']}
            check(assets == {p.name: 'sha256:' + digest(p) for p in files[tag]},
                  '远端资产校验失败，停止发布 ' + tag)
            if release['isDraft']:
                pending.append((component, tag))
        check_tip(sha)
        for component, tag in pending:
            run('gh', 'release', 'edit', tag, '-R', REPO, '--draft=false',
                '--latest=' + ('true' if component == 'toolbox' else 'false'))
    # Exercise the same anonymous release URLs as the installed desktop app.
    with tempfile.TemporaryDirectory() as temp:
        for component, tag in items:
            for source in files[tag]:
                path = Path(temp) / source.name
                download(f'https://github.com/{REPO}/releases/download/{tag}/{path.name}', path)
                check(digest(path) == digest(source), '下载文件与发布文件不同')
            verify_asset(component, folder, Path(temp) / files[tag][0].name)
        manifests = ['updates/v1/stable.json']
        if any(k == 'toolbox' for k, _ in items):
            manifests.append('updates/stable.json')
        if mode == '--publish':
            check_tip(sha)
            for name in manifests:
                shutil.copyfile(DIST / name, name)
            run('git', 'add', '--', *manifests)
            run('git', 'commit', '-m', 'release: publish verified macOS update feeds', '--', *manifests)
            run('git', 'push', 'origin', 'HEAD:main')
        for name in manifests:
            path = Path(temp) / 'feed'
            for attempt in range(6):
                download(f'https://raw.githubusercontent.com/{REPO}/main/{name}', path)
                if digest(path) == digest(DIST / name):
                    break
                time.sleep(5)
            check(digest(path) == digest(DIST / name), '公开清单尚未同步 ' + name)
    print('所有公开发布包、签名及更新通道验证通过')


if __name__ == '__main__':
    main(sys.argv[1] if len(sys.argv) == 2 else '')
