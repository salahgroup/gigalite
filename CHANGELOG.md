# Changelog

Each version is published on the [Releases](../../releases) page.

## 1.0.3 (2027-01-01)

- Security: `zbus` 6.11.1 -> 6.12.0, which fixes a deadlock that could stop a D-Bus service from answering on Linux (RUSTSEC-2026-0752).

## 1.0.2 (2026-12-30)

- Security: `zbus` 6.9.0 -> 6.11.1, which fixes a denial of service over D-Bus on Linux (RUSTSEC-2026-0740).
- Includes the changes of 1.0.1.

## 1.0.1 (2026-12-27, not published)

- `resvg` 0.45 -> 0.51, and four adapted libraries in [`vendor`](vendor/README.md), to avoid packages with security notices.

## 1.0.0 (2026-12-27)

- First release.
