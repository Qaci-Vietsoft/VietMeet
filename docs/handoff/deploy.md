# Cloud test deployment

Deploy configuration and operating instructions are in [deploy/test](../../deploy/test/README.md). The cloud configuration disables dev sign-in, anonymous PoC meeting routes and R2 access. Backend must implement the invite and rate limits, authenticated meeting grants and M13 accounting before enabling those paths.

Use the HTTPS checks in the deployment README. Compose regression tests run with `scripts/dev.sh up` and `scripts/dev.sh test`. The scheduled workflow requires the default branch and a separately budgeted Render workspace. Leave its opt-in variable unset while VietMeet shares VietCalendar’s free instance hours.
