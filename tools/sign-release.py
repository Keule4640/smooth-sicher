#!/usr/bin/env python3
"""Prepares a release away from GitHub: signs the program and writes what goes on the branch `release-files`.

    python tools/sign-release.py <smooth.exe> <smooth_player_klang.dll> <x.y.z> <private key.pem> <output folder>

The library is the one the program was built with; `tools/build-release.sh` makes both.

Needs the package `cryptography`. The key is an Ed25519 key in PKCS8 PEM and must lie outside of the repository.
"""
import argparse
import getpass
import hashlib
import re
import struct
import sys
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat, load_pem_private_key

ROOT = Path(__file__).resolve().parents[1]
REPO = "Keule4640/smooth-sicher"
SIGNED = "<!-- signature: "


def stop(why):
    sys.exit(f"sign-release: {why}")


def constant(source, name):
    found = re.search(rf'^(?:pub )?const {name}: &str = "([^"]*)";', source, re.M)
    return found[1] if found else stop(f"{name} is not in release.rs")


def private_key(given):
    """Neither the file nor the place a link leads to may be inside a repository, or it could be published by accident."""
    path = Path(given).expanduser().absolute()
    for p in {path, path.resolve()}:
        for d in p.parents:
            if d.resolve() == ROOT or (d / ".git").exists():
                stop("the private key is inside a repository. Move it somewhere else first")
    try:
        pem = path.read_bytes()
    except OSError as e:
        stop(f"the private key cannot be read: {e.strerror}")
    try:
        try:
            key = load_pem_private_key(pem, None)
        except TypeError:
            key = load_pem_private_key(pem, getpass.getpass("Password of the key: ").encode())
    except Exception:
        stop("this is not a private key in PEM, or the password is wrong")
    return key if isinstance(key, Ed25519PrivateKey) else stop("this is not an Ed25519 key")


def section(version):
    """What the changelog says about this version."""
    lines, on = [], False
    for line in (ROOT / "CHANGELOG.md").read_text(encoding="utf-8").splitlines():
        if line.startswith("## "):
            on = line[3:].split()[:1] == [version]
        elif on:
            lines.append(line)
    text = "\n".join(lines).strip()
    if not text:
        stop(f"CHANGELOG.md has no section for {version}")
    if "<!--" in text:
        stop("the changelog section holds a comment, which could be taken for the signature")
    return text


def resources(exe):
    """What is in the program besides code: kind → [(name, place in the file, size)]."""
    u16 = lambda at: struct.unpack_from("<H", exe, at)[0]
    u32 = lambda at: struct.unpack_from("<I", exe, at)[0]
    pe = u32(0x3C)
    if exe[pe : pe + 4] != b"PE\0\0" or u16(pe + 24) != 0x20B:
        raise ValueError("no 64-bit program")
    table = pe + 24 + u16(pe + 20)
    sections = [struct.unpack_from("<4I", exe, table + 40 * n + 8) for n in range(u16(pe + 6))]

    def place(rva):
        for _, start, size, raw in sections:
            if start <= rva < start + size:
                return raw + rva - start
        raise ValueError("an address outside of the file")

    # The third entry of the data directory.
    rva = u32(pe + 24 + 112 + 2 * 8)
    if not rva:
        return {}
    root = place(rva)

    def entries(at):
        for n in range(u16(at + 12) + u16(at + 14)):
            yield u32(at + 16 + 8 * n), u32(at + 20 + 8 * n)

    found = {}
    # Kind, name and language, one below the other. The highest bit says that there is more below.
    for kind, names in entries(root):
        for name, tongues in entries(root + (names & 0x7FFFFFFF)):
            for _, leaf in entries(root + (tongues & 0x7FFFFFFF)):
                found.setdefault(kind, []).append((name, place(u32(root + leaf)), u32(root + leaf + 4)))
    return found


def check(exe, dll, version):
    """A program that lacks something, or tells about the computer it was made on, is not signed."""
    if exe[:2] != b"MZ" or len(exe) > 64 << 20:
        stop("this is not a Windows program, or bigger than the 64 MB an update may have")
    if dll[:2] != b"MZ":
        stop("the library is not a Windows library")
    if dll not in exe:
        stop("the program does not contain this library. Build the library first, then the program with SMOOTH_KLANG")
    if f"Smooth/{version}".encode() not in exe:
        stop(f"the program is not version {version}")
    try:
        parts = resources(exe)
        icons = {name for name, _, size in parts.get(14, []) if size}
        if not {1, 2, 3} <= icons:
            stop("the program lacks its own icon, or the one of Smooth Player or of the task manager")
        if not any(size for _, _, size in parts.get(24, [])):
            stop("the program has no manifest")
        infos = [exe[at : at + size] for _, at, size in parts.get(16, [])]
        if not infos:
            stop("the program has no version information")
        # The fixed part begins with this number; the version is eight bytes after it.
        at = infos[0].index(b"\xbd\x04\xef\xfe")
        minor, major, _, patch = struct.unpack_from("<4H", infos[0], at + 8)
        if f"{major}.{minor}.{patch}" != version:
            stop(f"the version information says {major}.{minor}.{patch}, not {version}")
    except (struct.error, ValueError, RecursionError):
        stop("the resources of the program cannot be read")
    for folder in ("/root/", "/home/", "C:\\Users\\"):
        if folder.encode() in exe or folder.encode("utf-16-le") in exe:
            stop(f"the program contains a path with {folder}. Build it with tools/build-release.sh")


def main():
    a = argparse.ArgumentParser(description="Sign a release of Smooth.")
    a.add_argument("exe", type=Path)
    a.add_argument("dll", type=Path, help="smooth_player_klang.dll that the program was built with")
    a.add_argument("version")
    a.add_argument("key", help="private key, PKCS8 PEM, outside of the repository")
    a.add_argument("out", type=Path, help="folder for smooth.exe, notes.md and version.txt")
    a = a.parse_args()

    # The same form as `Version` in release.rs writes it, or the signed text would differ.
    if not re.fullmatch(r"(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}", a.version, re.A):
        stop("the version has to look like 0.9.0")
    source = (ROOT / "crates/core/src/release.rs").read_text(encoding="utf-8")
    if constant(source, "REPO") != REPO:
        stop("REPO in release.rs is another repository")
    cargo = re.search(r'^version = "([^"]*)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)
    if not cargo or cargo[1] != a.version:
        stop(f"Cargo.toml says {cargo[1] if cargo else 'nothing'}, not {a.version}")
    notes = section(a.version)

    key = private_key(a.key)
    public = key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw).hex()
    print(f"public key: {public}")
    if public != constant(source, "KEY"):
        stop("this is not the key in release.rs; no running copy would accept the signature")

    try:
        program, library = a.exe.read_bytes(), a.dll.read_bytes()
    except OSError as e:
        stop(f"{e.filename} cannot be read: {e.strerror}")
    check(program, library, a.version)

    out = a.out.resolve()
    if out in Path(a.key).expanduser().resolve().parents:
        stop("the private key is inside the output folder")
    out.mkdir(parents=True, exist_ok=True)
    exe = out / "smooth.exe"
    if not (exe.exists() and exe.samefile(a.exe)):
        # Exactly what was checked, even if the file has changed since.
        exe.write_bytes(program)

    def statement(data):
        return f"{REPO}\n{a.version}\n{len(data)}\n{hashlib.sha256(data).hexdigest()}\n".encode()

    signature = key.sign(statement(program)).hex()
    (out / "notes.md").write_bytes(f"{notes}\n\n{SIGNED}{signature} -->\n".encode())
    (out / "version.txt").write_bytes(f"{a.version}\n".encode())

    # Once more, from what is on the disk and the key in the program.
    written = (out / "notes.md").read_text(encoding="utf-8").split(SIGNED)[1].split(" -->")[0]
    try:
        Ed25519PublicKey.from_public_bytes(bytes.fromhex(constant(source, "KEY"))).verify(bytes.fromhex(written), statement(exe.read_bytes()))
    except Exception:
        for name in ("notes.md", "version.txt"):
            (out / name).unlink(missing_ok=True)
        stop("the signature does not fit what was written")
    print(f"sha256: {hashlib.sha256(program).hexdigest()}\nsigned and checked: Smooth {a.version} in {out}")


if __name__ == "__main__":
    main()
