# Changing Smooth

Start with [docs/DESIGN.md](docs/DESIGN.md); it is short and says which rules must hold.

## Building

[Rust](https://rustup.rs) and the Visual Studio C++ build tools are all that is needed.
Which version of Rust is in `rust-toolchain.toml`; `rustup` fetches it by itself the first time.

```
cargo build -p smooth-shell --profile fast     builds in seconds, runs like the release
target\fast\smooth.exe --try                   beside your taskbar, no keys taken
```

Smooth Player is in the same program, also as a copy named `smooth-player.exe`. Its equalizer is a library of its own, `smooth_player_klang.dll`, which the
program carries inside. For that it has to be built first, and the variable `SMOOTH_KLANG` has to say where it is when `smooth-shell` is built.
Without the variable everything works except the equalizer.

Smooth Task Manager is in there too, as a copy named `smooth-tasks.exe`. It asks Windows for administrator rights when it starts; `--replace` lets it open instead of the one of Windows, `--restore` undoes that; `--limited` starts it
without, and `--render <page> out.png` paints a page (`processes`, `menu`, `graph0`…, `startup`, `services`) without a window.

Please use `--try` while working. If you do hide the taskbar and something goes wrong, `smooth --restore` brings it back.

## Before you send a change

```
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

The branch to work from, and to send pull requests to, is `smooth-sicher`. GitHub runs these checks for every pull request and for every push to that branch,
and for no other. It treats warnings as errors.

- Logic belongs in `core`, with a test. A bug that can be tested gets a test that failed before the fix.
- A change to a view comes with a picture: `smooth --render home out.png`, dark and light, and once with `pl`, since Polish texts are longer.
- Nothing may run while nothing happens. After a change to timers or animations, look at the processor time of an idle copy.
- Anything near the taskbar must survive `taskkill /F` at any moment.
- `unsafe` stays in `platform`, `compose` and the few window files of `shell`, close to the call that needs it.
- Texts of the interface go through `tr("…")`. English is the key; German is in `crates/core/src/de.txt`, Polish in `pl.txt` beside it,
  one line each.
- New dependencies need a reason. There are few on purpose.

## Making a release

A release is built and signed on a computer of the maintainer, not by GitHub. The program installs an update only with a signature by the key whose
public half is in `crates/core/src/release.rs`. The private half never comes near this repository.

1. Write a section `## x.y.z` at the top of [CHANGELOG.md](CHANGELOG.md). It is the text of the release and what people read before they update.
   Use headings, lists and plain sentences; the program shows nothing else.
2. Set the same version in `Cargo.toml`, and run `cargo check` so that `Cargo.lock` follows. Commit, push to `smooth-sicher`, and wait for the tests.
3. Build on Linux with `tools/build-release.sh`. It needs the Rust target `x86_64-pc-windows-gnu` (`rustup target add` inside this folder, again after each new version of Rust), `cargo-zigbuild` with zig, and
   `x86_64-w64-mingw32-windres`. The order matters: first the equalizer library, then the program that contains it. The script does both, keeps the
   folders of your computer out of them, and prints where they are. Try the program on Windows, alone in a folder.
4. Sign it. This needs Python with `cryptography`, and writes `smooth.exe`, `notes.md` and `version.txt`:

   ```
   python tools/sign-release.py <smooth.exe> <smooth_player_klang.dll> x.y.z <private key.pem> <folder outside the repository>
   ```

   It refuses a program that does not contain exactly this library, has another version, lacks icons, manifest or version information, or
   contains a path like `/home/…`.
5. Commit these three files to the branch `release-files`, and push it.
6. Then press "Run workflow" at Actions → release on GitHub, or push the tag `vx.y.z`.

[The workflow](.github/workflows/release.yml) takes the version from `version.txt` and publishes exactly these files. Every running copy offers the new version
within about six hours. Do not edit the signature line in the text of a release. To take a release back, delete it on GitHub and publish a higher number:
nobody goes back to a lower one.

## Reporting a problem

Say which build of Windows you have (`winver`), how many screens and at what scaling, and whether it also happens with `--try`. If Smooth ended by itself,
add `%LOCALAPPDATA%\Smooth\crash.txt`.

## Licence

Contributions to `motion`, `shapes` and `compose` are under MIT or Apache-2.0, at the choice of whoever uses them; everything else is under GPL-3.0.
