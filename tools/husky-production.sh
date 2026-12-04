#!/usr/bin/env bash
# The hosted production image for the Pixel 8 Pro (husky): tools/akita-production.sh with the board named (one kernel serves both; the board decides the signing template and the base build).
# Usage: tools/husky-production.sh [<husky factory zip of the base build> | --template <signed boot partition>]
exec /mnt/Harbor/Code/ferros/tools/akita-production.sh husky "$@"
