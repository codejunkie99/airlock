# Follow-ups after the license merge

Left from review of PR #5 (`a306593`). Not fixed there so the merge would not keep restarting checks.

## Licensing races still open

- A missing-activation recovery in `backend/src/app.js` writes the license record back with an ordinary `writeRecord`. If a refund marks the key revoked after that read and before the write, the write can set the key active again. Downloads would accept it.
- Two overlapping deactivations from the same Mac can both pass the first device check. After the first clears the binding and another Mac activates, the late request can clear the new Mac's binding without deactivating that Mac at Polar.
- Checkout can create a license record with `writeRecord` after an activation or a refund already wrote one, and overwrite that newer record.
- If a customer already has a granted tokenmaxx key, checkout can return that older key for a new purchase before the new grant arrives. The receipt page then stops polling.
- If the order webhook and the grant webhook pass each other, neither may publish `claim:<device>`. The Mac keeps polling and does not auto-activate. The key can still be pasted from the receipt if checkout returns it.

## Considered and left

Installer downloads (`/api/download/mac`, `/api/download/windows`, and `/api/download/file`) accept a valid, non-revoked key even when the request's device id is not the Mac's Keychain id. The receipt page uses a browser id, which is a different value. Requiring a match would block a buyer from downloading after the app activates. Updates still require the key to be bound to that Mac. A leaked key can fetch the installer until the key is revoked.

`scripts/preflight.sh` parses. The Sparkle signing step in `.github/workflows/release.yml` does not contain a stray command that aborts the upload.
