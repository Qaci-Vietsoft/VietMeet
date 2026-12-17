# Cloud test deployment

Deploy configuration and operating instructions are in [deploy/test](../../deploy/test/README.md). The cloud configuration disables dev sign-in and R2 access; the anonymous PoC meeting routes were removed in M8. The invite gate, rate limit and authenticated meeting grants exist; M13 accounting is still needed before enabling R2.

Use the HTTPS checks in the deployment README. Compose regression tests run with `scripts/dev.sh up` and `scripts/dev.sh test`. The scheduled workflow requires the default branch and a separately budgeted Render workspace. Leave its opt-in variable unset while VietMeet shares VietCalendar’s free instance hours.
