Public, non-secret test-only identity for loopback simulator acceptance. Its private key is deliberately distributed with tests; never trust it outside the suite or use it in product configuration. The CA signing key was discarded. Linux stress acceptance generates fresh ephemeral identities instead.

`wildcards.pem` is a separate public certificate for offline name queries only.
It was generated with rcgen 0.13.2 using
`generate_simple_self_signed(["*.example.com", "host*.my.test", "*city.some.test", "*.invalid"].map(String::from).to_vec())`.
No key was saved. The certificate is never installed as a trust anchor.
