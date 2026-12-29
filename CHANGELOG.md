# Changelog

The format is that of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

The first version, 0.1.0, isn't released yet.

### Added

- Pairing with Aeri (Aeri Link 1) and with Prism Music (Prism Connect 2) by their usual codes, kept in the desktop's keyring.
- Moving the music both ways, playing or paused, with its queue, from Prism, from Aeri and from the command line. The device that's left stops last.
- Prism's live view (`pair phone --live`): each device shows and controls what the other plays. With it, music also moves to a phone that's locked, or has Prism in the background, while Prism's player is up.
- Finding both on the network, and finding them again.
- A command line, a local socket for widgets, and `doctor`.
- A systemd user unit, a PKGBUILD for review, and scripts to install and remove it.
