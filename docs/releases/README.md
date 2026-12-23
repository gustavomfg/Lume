# Release notes

`shell-release.yml` publishes a `rust-vX.Y.Z` tag only when `docs/releases/<tag>.md` exists for that tag. Write the notes
of a version here before tagging it.

A `lume-vX.Y.Z` tag starts no workflow. It marks a pre-release published by hand with the unsigned installers and the
`SHA256SUMS` of a `build-installers` run on the tagged commit. The updater feed is not touched.

- [lume-v0.2.0](lume-v0.2.0.md)
