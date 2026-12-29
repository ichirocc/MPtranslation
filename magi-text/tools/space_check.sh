#!/bin/sh
# Fails when a rule reads spaces as ASCII only. On Android \s is every Unicode space (U+00A0, U+3000, ...), so a
# hand-written ' ' | '\t'..='\r' gives another answer than the phone for a sentence that ends in a full-width space.
# Write j::space (check/jregex.rs) for \s and j::trim for String.trim(). A line that is ASCII on purpose says which
# Java call it follows in a comment with "ascii:" on the same line or the line above.
cd "$(dirname "$0")/.." || exit 2
found=$(grep -rnE -B1 "'\\\\t' *\.\.= *'\\\\r'|is_ascii_whitespace|split_ascii_whitespace|trim_ascii" src examples --include='*.rs' \
    | grep -v '^src/check/jregex.rs' \
    | awk '/ascii:/ { skip = 2 } { if (skip > 0) skip--; else if ($0 ~ /^[^ ]+\.rs:[0-9]+:/) print }')
if [ -n "$found" ]; then
    echo "spaces read as ASCII only (use j::space, or say why in a comment with \"ascii:\"):"
    printf '%s\n' "$found"
    exit 1
fi
