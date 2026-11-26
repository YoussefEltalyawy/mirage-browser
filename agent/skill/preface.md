## Mirage: identity, profiles, and the user's logins

Mirage gives every agent its own browser profile: its own cookies, logins, and
storage, separate from the user's Personal profile and from other agents.

- Identify yourself once per shell with the `MIRAGE_AGENT` environment variable,
  set to your product name, for example `MIRAGE_AGENT=claude-code`,
  `MIRAGE_AGENT=codex`, `MIRAGE_AGENT=devin`. Mirage creates your profile on
  first use, and `taskSpace()` uses it by default. Keep the same name across
  runs so your earlier logins are still there.
- Logins the user completes during a hand-off are saved in your profile, so
  you do not need to ask again next time.
- The user's Personal profile (their own logins) is available only with their
  approval for each Space. Use it only when the task needs the user's own
  account and your profile is not signed in. Pass the `personal` profile id
  when creating the Space: `await taskSpace("goal", { profileId: "personal" })`;
  Mirage asks the user, and a refusal fails the call. Do not retry a refused
  request; tell the user instead.
- While you control a Space the user sees it as yours and can take it over at
  any time. When they do, stop as described under "User control".

