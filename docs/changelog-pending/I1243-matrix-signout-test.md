### Internal

- The test that checks the Matrix sign-out against the real server no longer fails when the client renewed its access token shortly before: it checks every token of the session and counts the renewals in its failure message (#1243).
