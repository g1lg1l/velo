#!/bin/sh
# Colors live only in the theme (CONTRIBUTING.md, UI rules). Run by CI and by .githooks/pre-push.
cd "$(dirname "$0")/.." || exit 1
if grep -rnE "Color32::from_[a-z_]+\(\s*([0-9]|0x)" crates --include=*.rs | grep -v "^crates/velo/src/theme.rs:"; then
  echo "Use theme tokens instead of Color32 literals"
  exit 1
fi
