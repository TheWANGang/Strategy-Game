# Networking decisions

How peers find each other and move bytes, in the browser and natively. Nothing
here depends on what the bytes mean.

## Records

- [0003: Transport: WebRTC in a star around the host](0003-transport-webrtc-star.md)

## Open questions

| Question | Also affects |
|----------|--------------|
| Where signaling, STUN and TURN run, who maintains them, and who pays | none |
| Use an existing crate that covers browser and native WebRTC (for example `matchbox`), or build on lower-level crates? | none |
