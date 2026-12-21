# Test data

- `propfind_depth1.xml` and `propfind_depth0_file.xml` were recorded from the Nextcloud
  container started by `scripts/test-server-up.sh` (user `admin`), using the same
  `PROPFIND` body as `listing.rs`, on a folder holding a plain file, a file with a
  non-ASCII name (`café 日本.txt`), a file named `hash#and?query%pct &amp.txt`, and a
  subfolder with a space in its name.
- `propfind_variant.xml` is hand-written. It uses an uppercase `D:` prefix, absolute-URL
  hrefs, a server installed under `/nextcloud/`, and an XML entity in a name, to cover
  servers and proxies that format responses differently.
