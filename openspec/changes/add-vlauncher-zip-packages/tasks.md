# Tasks: publish V-Launcher zip packages

- [x] 1.1 Delta spec: add "Portable packages for V-Launcher"; `openspec validate --all --strict`
- [ ] 1.2 Spec approved by the reviewer before the merge
- [x] 2.1 `f-app.toml` to the V-Eco schema with the three platforms; `v-dev validate` by hand
- [x] 2.2 `scripts/feco_zip.py` (pack, check) and the zip steps in `desktop-release.yml`
- [x] 3.1 Docs: `docs/v-launcher-packages.md`
- [ ] 3.2 CI green on Linux, Windows, macOS
- [ ] 3.3 T: verification session on the build (open each zip, run the entry)
- [ ] 3.4 After the merge: archive the change
