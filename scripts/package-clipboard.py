#!/usr/bin/env python3
"""Build an independent signed worker + UI archive. No GitHub writes."""
import json
import os
import platform
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
os.chdir(ROOT)
TARGET = Path(os.environ.get('CARGO_TARGET_DIR', 'target')).resolve()
TEST = sys.argv[1:] == ['--test']
if not TEST and sys.argv[1:]:
    sys.exit('usage: scripts/package-clipboard.py [--test]')
if platform.system() != 'Darwin' or platform.machine() != 'arm64':
    sys.exit('Requires Apple Silicon macOS')
os.environ.pop('TOOLBOX_RELEASE_TARGET', None)
TARGET.mkdir(exist_ok=True, parents=True)
stage = Path(tempfile.mkdtemp(prefix='clipboard-', dir=TARGET))
inbox = stage/'inbox'
inbox.mkdir()
profile = 'debug' if TEST else 'release'
sign = TARGET/profile/'toolbox-updater'
flags = [] if TEST else ['--release']
key = stage/'test.key' if TEST else Path(os.environ['TOOLBOX_SIGNING_KEY_PATH'])
os.environ.pop('TOOLBOX_SIGNING_KEY_PATH', None)


def run(*args, signing=False, **kwargs):
    env = dict(os.environ)
    if signing:
        env['TOOLBOX_SIGNING_KEY_PATH'] = str(key)
    subprocess.run(args, check=True, env=env, **kwargs)


def build(version, binary):
    archive = inbox/f'clipboard-{version}-macos-aarch64.zip'
    identity = dict(id='clipboard', version=version, apiVersion=1, minHostVersion='1.1.0',
                    capabilities=['clipboard', 'local-history', 'global-hotkey'])
    worker = stage/'plugin-clipboard'
    shutil.copy(binary, worker)
    run('codesign', '--force', '--sign', '-' if TEST else os.getenv('TOOLBOX_MACOS_IDENTITY', '-'), worker)
    run('codesign', '--verify', '--strict', worker)
    probe = subprocess.check_output([worker, '--probe'], input=b'{"seq":1,"command":"ping","args":null}\n')
    hello = json.loads(probe.splitlines()[0])
    if hello != dict(type='ready', id='clipboard', version=version, api=1, capabilities=identity['capabilities']):
        sys.exit('插件握手失败')
    with zipfile.ZipFile(archive, 'x', compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr('plugin.json', json.dumps(identity))
        z.write(worker, 'plugin-clipboard')
        for name in ['main.js', 'style.css']:
            z.write(ROOT/'target/clipboard-ui'/name, 'ui/'+name)
    run(sign, 'stable', inbox, 'clipboard', version, '1.1.0', archive,
        '默认轻盈列表，空格展开双栏预览，搜索时用 ⇧ ↵ 切换。长文本按需加载。搭配 Toolbox 1.1.1 可调整背景透明度和弹出位置。', signing=True)
    run(sign, 'verify', 'stable', inbox, 'clipboard', archive)
    return archive


run('cargo', 'build', '--locked', *flags, '-p', 'plugin-clipboard', '-p', 'toolbox-updater')
run('node_modules/.bin/vue-tsc', '--noEmit', cwd='web')
run('node_modules/.bin/vite', 'build', '-c', 'vite.optional.ts', cwd='web')
if TEST:
    run(sign, 'keygen', stage/'public.key', signing=True)
else:
    if not os.getenv('TOOLBOX_MACOS_IDENTITY') and os.getenv('TOOLBOX_ALLOW_ADHOC') != 'yes':
        sys.exit('请设置签名身份或显式允许本地临时签名')
    shutil.copy('updates/public.key', stage/'public.key')
    base = ROOT/'registry/optional/stable.json'
    if base.exists():
        shutil.copy(base, inbox)
shutil.copy(stage/'public.key', inbox)
version = re.search(r'^version = "([0-9.]+)"', Path('plugins/clipboard/Cargo.toml').read_text(),re.M)[1]
archive = build(version, TARGET/profile/'plugin-clipboard')
if TEST:
    shutil.copy(inbox/'stable.json', stage/'first.json')
    src = stage/'src'
    for folder in ['crates/plugin-api','crates/native-runtime','plugins/clipboard']:
        shutil.copytree(ROOT/folder,src/folder)
    shutil.copy('Cargo.lock',src)
    (src/'Cargo.toml').write_text('[workspace]\nresolver="2"\nmembers=["plugins/*","crates/*"]\n[workspace.package]\n'+Path('Cargo.toml').read_text().split('[workspace.package]')[1])
    manifest = src/'plugins/clipboard/Cargo.toml'
    major,minor,patch = version.split('.')
    newer = f'{major}.{minor}.{int(patch)+1}'
    manifest.write_text(manifest.read_text().replace(f'version = "{version}"', f'version = "{newer}"'))
    run('cargo','build','--offline','--manifest-path',src/'Cargo.toml','--target-dir',stage/'build','-p','plugin-clipboard')
    build(newer,stage/'build/debug/plugin-clipboard')
    shutil.copy(inbox/'stable.json',stage/'second.json')
    shutil.copy(stage/'first.json',inbox/'stable.json')
    key.unlink()
    shutil.rmtree(stage/'build')
    (TARGET/'clipboard-fixture').write_text(str(stage))
print(stage)
