#!/usr/bin/env bash
set -euo pipefail

/usr/local/bin/antithesis-workload wait-ready
/opt/antithesis/setup-complete.sh
exec sleep infinity
