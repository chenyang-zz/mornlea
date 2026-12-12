# Region format

`region` owns region file format primitives, bank selection, sector allocation, coordinates, and `RegionKey`. It is a storage leaf and must not depend on chunk or root-store orchestration.

- Preserve the dual-bank format and reject corrupt banks. Allocate only free extents, using first-fit before extending the file.
- Use floor division for negative chunk coordinates.
- Keep compression policy hooks as caller-injected test and container seams. Do not put storage policy in the format layer.

## Focused checks

`go test ./packages/server/storage/region -race -count=1`.
