GPUI 0.2.2 depends indirectly on xattr 0.2.3. Linux libc no longer exports
the deprecated ENOATTR alias. `src/sys/mod.rs` uses ENODATA on Linux and
Android, preserving ENOATTR on the BSD and macOS targets. No API changes.
