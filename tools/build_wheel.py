#!/usr/bin/env python3
"""Builds a Python wheel of NormNorm: the `normnorm` package plus the shared library of the `normnorm-ffi` crate.

    cargo build --release -p normnorm-ffi
    python tools/build_wheel.py                                  # a wheel for this machine into dist/
    python tools/build_wheel.py --lib path/to/libnormnorm_ffi.so --platform manylinux_2_31_x86_64

The wheel is `py3-none-<platform>`: the package only needs `ctypes`, so one wheel serves every Python 3 of its platform. The
platform tag is the one of the machine that built the library; for Linux build in an image whose glibc is not newer than the
one you run on (scripts/build_linux_wheel.sh does it in Debian 11, glibc 2.31, which serves Ubuntu 22.04 and later).
Only the standard library is used.
"""
import argparse
import base64
import hashlib
import platform
import re
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGE = ROOT / 'crates' / 'normnorm-ffi' / 'python' / 'normnorm'


def workspace_version() -> str:
    text = (ROOT / 'Cargo.toml').read_text(encoding='utf-8')
    return re.search(r'^version\s*=\s*"([^"]+)"', text, re.M).group(1)


def default_library() -> Path:
    names = {'win32': 'normnorm_ffi.dll', 'darwin': 'libnormnorm_ffi.dylib'}
    return ROOT / 'target' / 'release' / names.get(sys.platform, 'libnormnorm_ffi.so')


def default_platform() -> str:
    machine = platform.machine().lower().replace('-', '_')
    if sys.platform == 'win32':
        return 'win_amd64' if machine in ('amd64', 'x86_64') else 'win_arm64'
    if sys.platform == 'darwin':
        return 'macosx_11_0_' + ('arm64' if machine == 'arm64' else 'x86_64')
    return 'manylinux_2_31_' + machine


def record_line(name: str, data: bytes) -> str:
    digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b'=').decode()
    return f'{name},sha256={digest},{len(data)}'


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--lib', type=Path, default=default_library())
    parser.add_argument('--platform', default=default_platform())
    parser.add_argument('--out', type=Path, default=ROOT / 'dist')
    args = parser.parse_args()
    if not args.lib.exists():
        sys.exit(f'{args.lib} not found: run `cargo build --release -p normnorm-ffi` first')

    version = workspace_version()
    dist_info = f'normnorm-{version}.dist-info'
    files = {
        'normnorm/__init__.py': (PACKAGE / '__init__.py').read_bytes(),
        'normnorm/robot.py': (PACKAGE / 'robot.py').read_bytes(),
        f'normnorm/{args.lib.name}': args.lib.read_bytes(),
        f'{dist_info}/licenses/LICENSE-opencorpora.md': (ROOT / 'crates' / 'normnorm' / 'data' / 'LICENSE-opencorpora.md').read_bytes(),
        f'{dist_info}/top_level.txt': b'normnorm\n',
        f'{dist_info}/METADATA': (
            'Metadata-Version: 2.3\n'
            'Name: normnorm\n'
            f'Version: {version}\n'
            'Summary: Russian text normalization for speech synthesis: numbers, abbreviations, case and gender endings, orthoepy\n'
            'License-Expression: MIT OR Apache-2.0\n'
            'License-File: LICENSE-opencorpora.md\n'
            'Requires-Python: >=3.8\n'
            'Description-Content-Type: text/plain\n\n'
            'The code is MIT OR Apache-2.0. The morphological dictionary compiled into the library is CC BY-SA 3.0 (OpenCorpora):\n'
            'see licenses/LICENSE-opencorpora.md.\n'
        ).encode('utf-8'),
        f'{dist_info}/WHEEL': (
            f'Wheel-Version: 1.0\nGenerator: normnorm tools/build_wheel.py\nRoot-Is-Purelib: false\nTag: py3-none-{args.platform}\n'
        ).encode('utf-8'),
    }
    record = [record_line(name, data) for name, data in files.items()] + [f'{dist_info}/RECORD,,']
    files[f'{dist_info}/RECORD'] = ('\n'.join(record) + '\n').encode('utf-8')

    args.out.mkdir(parents=True, exist_ok=True)
    wheel = args.out / f'normnorm-{version}-py3-none-{args.platform}.whl'
    with zipfile.ZipFile(wheel, 'w', zipfile.ZIP_DEFLATED) as z:
        for name, data in files.items():
            z.writestr(name, data)
    print(f'{wheel}  {wheel.stat().st_size / 1e6:.1f} MB  ({args.lib.name}, {args.platform})')
    return 0


if __name__ == '__main__':
    sys.exit(main())
