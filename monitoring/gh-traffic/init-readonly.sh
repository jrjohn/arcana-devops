#!/bin/sh
# Runs once, on the first start of an empty gh-traffic-db: create the read-only login Grafana uses.
# The collector creates its tables later as gh_traffic, so default privileges cover them too.
# psql reads the password from its environment: arguments are visible to other processes.
set -eu
: "${GH_TRAFFIC_RO_PASSWORD:?}"
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" <<'SQL'
\getenv ro_pw GH_TRAFFIC_RO_PASSWORD
CREATE ROLE grafana_ro LOGIN PASSWORD :'ro_pw';
GRANT CONNECT ON DATABASE gh_traffic TO grafana_ro;
GRANT USAGE ON SCHEMA public TO grafana_ro;
GRANT SELECT ON ALL TABLES IN SCHEMA public TO grafana_ro;
ALTER DEFAULT PRIVILEGES FOR ROLE gh_traffic IN SCHEMA public GRANT SELECT ON TABLES TO grafana_ro;
SQL
