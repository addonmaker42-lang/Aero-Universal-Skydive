# Security and privacy

## Principles implemented in the core
- Model output is untrusted: only a fixed set of actions is accepted; shell execution does not exist.
- Every action is validated against the screen and limits before it is executed.
- Sensitive actions (send, publish, purchase, delete, account change) require explicit user confirmation.
- Screen content is untrusted input and can never change the user's task or the rules.
- The user can pause or stop at any time; stop cancels in-flight model and executor calls.
- API keys are held in a `Secret` type that never prints; they are never logged or put in URLs.

## Not implemented yet (do not assume these exist)
- Keystore-backed key storage, capture indicator, permission flows, overlay, AccessibilityService.
- The app currently requests **no** Android permissions.

## Reporting a vulnerability
Open a private security advisory on the GitHub repository (Security tab → Report a vulnerability). Do not post exploit details in public issues. Never commit API keys, tokens or signing keys; if one leaks, revoke it immediately.
