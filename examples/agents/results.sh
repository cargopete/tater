#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
UPDATE_AGENT_RESULTS=1 cargo test --offline --locked --test agents
