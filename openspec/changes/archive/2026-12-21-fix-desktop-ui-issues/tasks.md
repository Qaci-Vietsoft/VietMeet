# Tasks: fix desktop UI issues found in the v0.1.0 user test

Owners: **F** = Frontend worker, **T** = test agent (separate session).

## 1. Spec

- [x] 1.1 Delta specs for chat, calls, activity, teams-channels, meetings, presence-notifications; `openspec validate --all --strict`
- [ ] 1.2 Spec approved by the reviewer before the merge

## 2. Desktop

- [x] 2.1 F: stale call-ended pop-up, profile menu, message action row
- [x] 2.2 F: channel placeholder, sole-owner role button, lobby fit
- [x] 2.3 F: chat list contents and stable order; Activity badge; speed dial "+"; join-code reset
- [x] 2.4 F: colour emoji from the system font
- [x] 2.5 F: unit and UI tests for the above (new files only in `apps/desktop/tests/scenario`)

## 3. Checks

- [x] 3.1 Each fix tried in the real app on an isolated Xvfb against the local stack (screenshots in the PR)
- [x] 3.2 Whole test suite, clippy, `cargo fmt`, `openspec validate --all --strict`
- [ ] 3.3 T: separate verification session on the build (`docs/quy-trinh/11-kiem-thu-va-xac-minh.md`), before the merge
- [ ] 3.4 After the merge: archive the change
