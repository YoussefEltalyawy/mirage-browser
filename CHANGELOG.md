# Changelog

Notable Mirage releases are documented here. The format is inspired by [Keep a Changelog](https://keepachangelog.com/), and the project uses semantic version numbers.

## [0.15.2] - 2026-12-26

### Changed

- Pages stop drawing while Mirage is minimized, fully covered by other windows or behind the lock screen, which ends most background CPU and GPU use. Pages playing sound and agent tabs keep running.
- Decorative interface animations pause while Mirage is in the background, and the agent glow no longer repaints the whole page area.

## [0.15.1] - 2026-12-22

### Changed

- The Current command palette is now called Drift. Classic and Afterglow keep their layouts and use the same glass surface as Drift.
- Afterglow lines its results up with the search text, spaces them evenly under the header and keeps its moon scene while you type.

## [0.15.0] - 2026-12-21

### Added

- Choose a Current, Classic or Afterglow command palette in Settings > Appearance.
- PDF notes keep focus while typing, can be dragged by their grip, and count as one undo step per edit or drag.

### Changed

- At narrow widths, PDF tools and formatting controls dock below the page, and fit modes follow pane resizes.
- Extension Options are kept apart from primary actions, and toolbar-only actions run on the visible tab.

## [0.14.3] - 2026-12-20

### Added

- Personalize Space Home, resume recent work, and discover shortcuts in the Command Bar.
- Drag tabs to split a page or move to another Space. Undo tab moves and Clear Today.
- Save named split layouts, resume PDFs at the last reading position, and get warnings before losing PDF edits or interrupting downloads.
- Open supported extension side panels and use Mirage's temporary drawing tool for Page Marker.

### Changed

- Refined Settings search, the import picker, prompts, browser managers, and motion.
- Windows release checks now cover native interactions, signed upgrades, and rollback.

### Fixed

- Bookmarks and Downloads panels stay above sidebar tabs. Reordering short lists no longer flashes a scrollbar.
- History suggestions stay within the originating window, Space, and profile.

## [0.13.0] - 2026-12-17

### Added

- Persistent profile-scoped bookmarks with a star button, quick panel, and `mirage://bookmarks` manager.
- Executable `javascript:` bookmarklets, including browser-import support.
- Detailed application-update status with current/new version information, byte counts, percentage, and a download progress bar.
- Configurable browser-interface font selection from locally installed Windows font families.

## [0.12.2] - 2026-12-17

### Fixed

- PDF pages now preserve intrinsic page rotation when rendered.

## [0.12.1] and earlier

Earlier releases were primarily iterated through GitHub release notes and pull-request history.

[0.15.2]: https://github.com/YoussefEltalyawy/mirage-browser/releases/tag/v0.15.2
[0.15.1]: https://github.com/YoussefEltalyawy/mirage-browser/releases/tag/v0.15.1
[0.15.0]: https://github.com/YoussefEltalyawy/mirage-browser/releases/tag/v0.15.0
[0.14.3]: https://github.com/YoussefEltalyawy/mirage-browser/releases/tag/v0.14.3
[0.13.0]: https://github.com/YoussefEltalyawy/mirage-browser/releases/tag/v0.13.0
[0.12.2]: https://github.com/YoussefEltalyawy/mirage-browser/releases/tag/v0.12.2
