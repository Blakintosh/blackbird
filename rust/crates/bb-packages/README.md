# Blackbird packages

Installs `.harvest` asset packages, which [Harvester](https://github.com/Scobalula/Harvester) builds, into the Mod Tools folder.

A package is a `.tar.zst`. Loose files at its root describe it: `package.json` (only `name` is required), a readme and a licence. They come first, so they can be shown without reading the rest. Everything inside a folder installs to the same path under the Mod Tools folder, byte for byte.

## Installing

1. `inspect` reads the whole package without changing anything, and says which files are new, already there or would be replaced. It also lists GDT assets the Mod Tools already define in another file.
2. `install` unpacks to `<tools>\.blackbird\packages\<number>-<name>\files`. A damaged package or a full disk stops here, before anything in the Mod Tools changes.
3. The receipt is written, files being replaced move to `backup`, and the new ones move into place. If one can't, everything is put back.

A package with programs in it, or one that writes to `bin`, `gdtdb` or outside the Mod Tools folder, is refused.

## Removing

A receipt records what was at each path before. `remove` puts that back, except where a later package uses the same file: that package's receipt takes over the record instead. Files the user has changed since are left alone, and their backups move to `<tools>\.blackbird\backups`.

Installing a package with the same name as an installed one is an update: the new one goes in, then the old one is removed.

An install or removal that was cut off is finished or undone the next time packages are used.
