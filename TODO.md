# TODO

- **Going back from a pre-release.** Turning Settings → Updates → Offer pre-releases off does not downgrade:
  with a test build installed (say `v1.2.4-linux`), Gantry just waits for a regular release newer than it.
  Offer to go back to the newest regular release instead (on the update card, or when the box is unticked).
  Things to settle first:
  - A downgrade probably needs the `FULL` zip, as `UPDATE` zips are made to go over the release before them.
  - Back up the folder first, as updates do. Keep the user's files (`options.ini`, `controls.ini`, saves).
  - Warn about the shader cache: an older build may rebuild it (`Shader cache impact` in the notes).
  - The comparison: the revision only orders test builds of one version, so `v1.2.4-linux` (`v1.2.4`) and a
    later regular `v1.2.4` compare equal and are not offered as an update today.
