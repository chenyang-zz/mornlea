# Network codec

`codec` owns packet wire encoding, chunk snapshot compression, and length-prefixed frames. Protocol messages and validation belong to `packages/shared/network/protocol`.

- Reject noncanonical values, trailing bytes, invalid UTF-8, non-finite floats, and malformed packet IDs. Decoded packets must pass protocol validation.
- Check encoded, compressed, decoded, and record-count limits before allocation or decompression. Do not add a second frame implementation in transports.
- Keep wire goldens and fuzz coverage with this package. Change layouts only with explicit compatibility review.
- Depend only on `protocol` and `packages/shared/core`. Keep wire limits sourced through protocol constants.

## Focused checks

`go test ./packages/shared/network/codec -race -count=1`.
