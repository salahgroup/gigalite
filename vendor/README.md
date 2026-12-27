# Adapted libraries

These four libraries still depended, in their latest release, on packages with security notices. The copies here remove those packages and change nothing else for the user.

| Folder | Original | Change |
| --- | --- | --- |
| `accesskit_unix` | [accesskit_unix 0.24.2](https://crates.io/crates/accesskit_unix/0.24.2) | zbus 5 replaced by zbus 6.9 |
| `accesskit_atspi_common` | [accesskit_atspi_common 0.21.2](https://crates.io/crates/accesskit_atspi_common/0.21.2) | zvariant replaced by zbus 6.9 |
| `atspi-common` | [atspi-common](https://crates.io/crates/atspi-common/0.13.0) and [atspi-proxies 0.13.0](https://crates.io/crates/atspi-proxies/0.13.0) | zbus 6.9, reduced to the types that `accesskit_unix` uses |
| `sctk-adwaita` | [sctk-adwaita 0.10.1](https://crates.io/crates/sctk-adwaita/0.10.1) | window titles drawn with skrifa, using the code of version 0.12.0, instead of ab_glyph |

Each folder keeps the license of its authors. A folder can go, with its line in the `[patch.crates-io]` section of `Cargo.toml`, as soon as its authors publish a version without the packages concerned: RUSTSEC-2026-0192, 0370, 0371, 0372 and 0724.
