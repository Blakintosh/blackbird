# Blackbird packages

Installs `.zip` asset packages, which [Harvester](https://github.com/Scobalula/Harvester) builds, into the Mod Tools folder.

Loose files at the root of the zip describe the package: `package.json` (only `name` is required), a readme and a licence. Everything inside a folder installs to the same path under the Mod Tools folder, byte for byte.

## Installing

1. `inspect` reads the whole package without changing anything. It says which files are new or already there, which files and assets the Mod Tools have a different version of, and which assets the user's own GDTs define.
2. `install` unpacks into `<tools>\.blackbird\packages\store`. A damaged package or a full disk stops here, before anything in the Mod Tools changes. So does a package, or files it meets, that changed since `inspect`: `install` then returns what it would do now, to be reviewed again.
3. The moves to make are written to `packages.json`, then the files move into place. If one can't, everything is put back. An install or removal that was cut off is undone the next time packages are used.

A package with programs in it, or one that writes to `bin`, `gdtdb` or outside the Mod Tools folder, is refused.

Installing a package with the same name as an installed one is an update.

## Shared files and assets

Packages often have the same files and assets, in different versions. `Prefer` says which to use: the newest (the default), the package's, or the installed ones. The dates are the ones in the zip, which are in the author's local time, so they can be some hours off. The versions that aren't used wait in the store, and take over when the package above them is removed.

GDTs are merged asset by asset, so an asset is in one GDT only:

- An asset and everything derived from it stay in the same GDT.
- Assets the user changed in an installed GDT are kept (not their parents, which packages can still update), whatever `Prefer` says. Ones they deleted stay deleted, until a package that has them is installed.
- An update stays above the packages the version it replaces was above, so `Prefer` doesn't apply between those.
- GDTs no package installed are never edited. When one already has an asset, the package's copy is left out, unless the package has more assets derived from it.
- JSON GDTs aren't merged. They are replaced whole, like other files.

Scripts and other files are never merged.

## Removing

`remove` puts back what was there before, or the next version another package has. Files the user has changed since are left alone, and their originals are copied to `<tools>\.blackbird\backups`. If a kept original is gone, the removal still finishes and says which.
