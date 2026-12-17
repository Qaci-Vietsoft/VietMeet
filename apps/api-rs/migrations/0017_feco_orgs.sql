-- M16 F-Eco sign-in: an organisation is an F-Eco organisation (design.md §3.13).
ALTER TABLE orgs ADD COLUMN feco_org_id text UNIQUE;
