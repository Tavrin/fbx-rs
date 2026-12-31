#!/usr/bin/env bash
set -euo pipefail
python3 tools/release-checks/check.py "$1" 262144 -timeout=5 -rss_limit_mb=512 -malloc_limit_mb=512
