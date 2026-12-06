#!/bin/sh
# Fails the build when a copyleft license cannot be avoided in the dependency graph.
#
# Why this is not a grep. The earlier check was
#
#     grep -E '(AGPL|LGPL|GPL|MPL|EUPL|CPOL|SSPL|Nonstandard)'
#
# which produced two false alarms and would have missed a real one:
#
#   * It flagged pm-core and pm-server, which are this project's own crates and
#     are deliberately EUPL-1.2. Our license is a decision, not an intrusion.
#   * It flagged r-efi for "Apache-2.0 OR LGPL-2.1-or-later OR MIT". That OR
#     is a choice offered to us, and we take MIT or Apache-2.0. No copyleft
#     obligation attaches.
#   * It would have passed "MIT AND GPL-3.0" outright, because the word MIT is
#     present — while an AND is exactly the case where the copyleft term binds.
#
# So evaluate the expression instead of scanning for substrings:
#
#   - first-party crates are skipped; their license is chosen on purpose
#   - an AND requires every side to be satisfiable permissively
#   - an OR is satisfied when at least one offered option is permissive
#
# A crate only fails when no permissive reading of its own license expression
# exists.
#
#   cargo license --tsv | sh scripts/license-check.sh
set -eu

FIRST_PARTY="${FIRST_PARTY:-pm-core pm-server}"

awk -v first_party="$FIRST_PARTY" '
BEGIN {
    FS = "\t"
    # Permissive / public-domain terms we are willing to take.
    plist = "MIT Apache-2.0 BSD-2-Clause BSD-3-Clause ISC Zlib Unlicense BSL-1.0 0BSD Unicode-3.0"
    np = split(plist, p, " ")
    for (i = 1; i <= np; i++) PERMISSIVE[p[i]] = 1
    # The exception form is a single SPDX term that contains spaces, so it has to
    # be listed whole rather than arriving through the space-split list above.
    PERMISSIVE["Apache-2.0 WITH LLVM-exception"] = 1

    n_first = split(first_party, fp, " ")
    for (i = 1; i <= n_first; i++) skip[fp[i]] = 1
    bad = 0
}

# Column 5 is the license expression in `cargo license --tsv` output.
NR > 1 {
    name = $1
    lic  = $5
    if (name in skip || lic == "") next

    ok = 1
    unresolved = ""
    ng = split(lic, groups, / AND /)
    for (g = 1; g <= ng; g++) {
        no = split(groups[g], opts, / OR /)
        found = 0
        for (o = 1; o <= no; o++) {
            t = opts[o]
            gsub(/[()]/, "", t)
            gsub(/^[ \t]+|[ \t]+$/, "", t)
            if (t in PERMISSIVE) { found = 1; break }
        }
        if (!found) { ok = 0; unresolved = groups[g]; break }
    }

    if (!ok) {
        printf "%-28s %s\n", name, lic
        printf "%-28s   no permissive option: \"%s\"\n", "", unresolved
        bad++
    }
}

END {
    if (bad > 0) {
        printf "\n%d crate(s) carry a copyleft license with no permissive alternative.\n", bad
        printf "Adding one is a licensing decision, not a merge detail.\n"
        exit 1
    }
    print "Every dependency resolves to a permissive license."
}
'
