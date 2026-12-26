# Reviews of the standard's tools

Nothing is adopted blindly (AD-7): read a tool before its commit is pinned in the Dockerfile, and
the whole change before the pin moves. One section per commit, newest first, each with three
fields: `From:` (the commit before it, or none), `Ran:` and `Found:`. A flaw is reported to the
standard and corrected there; the pin waits.

## f31d654d15c6448bcf231029877a9b433fef4e81

From: none
Ran: the source of panic-sites, prove-checks, rust-checks and support, read, 2026-12-26; then this gate with each of its plants
Found: nothing. They start git, cargo, grep and bash, open no connection, and write only below .cache and to the two records
