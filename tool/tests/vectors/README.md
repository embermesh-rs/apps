# Golden vectors

`repo/` is a small repository, `dist/` the release that `ember-app pack` and `ember-sign` must make from it,
byte for byte. The package, the catalog and the signature were made by a separate Python program written
from `docs/format.md`, not by this tool. Never change them to make a test pass: if these bytes change,
every published package seems to have changed.

**The key is a throwaway test key that everybody can read**: its seed is the ASCII text
`throwaway test key, never use it`. Never use it, or its public key, for anything but these tests.
