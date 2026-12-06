# Stitch notes

Project: `Shizuku Relay`
Project ID: `16898629463527822568` (`projects/16898629463527822568`)
Design system: `assets/d86808b422bf4feda3395616038edb48`

Screens:

| Screen | Screen ID | Files |
|---|---|---|
| Home | `6bf4dd24908f48bdba1bc9d939772651` | `stitch/home.png`, `stitch/home.html` |
| Settings | `0a236b0da9694478bb65a8d5fd88cd65` | `stitch/settings.png`, `stitch/settings.html` |

File resource names:

- Home HTML: `projects/16898629463527822568/files/d6b1b08b9e1245e59c8ec1eeec8bdc95`
- Home PNG: `projects/16898629463527822568/files/8781bd85b9844cb9ac434512a014266c`
- Settings HTML: `projects/16898629463527822568/files/62d00edd4af4422ca54fd3a544a8e236`
- Settings PNG: `projects/16898629463527822568/files/2240258efe874d69baae312624933d2f`

Errors hit and resolution:

1. `create_project({title:"Shizuku Relay", deviceType:"MOBILE"})` returned the
   exact error `Request contains an invalid argument.`
   Resolved by calling `create_project({title:"Shizuku Relay"})`, which succeeded.
   The project was created as `PROJECT_DESIGN`.
2. `list_screens({projectId:"16898629463527822568"})` returned `{}` (no screens)
   even after generation completed. `get_project` also returned no
   `screenInstances`. Screen IDs were taken from the `generate_screen_from_text`
   response `outputComponents[].design.screens[].name` instead.
3. The first Home generation returned only the design-system component, so its
   screen ID was not retained. Home was generated again with the saved design
   system; the second response contained the Home screen ID above. No timed-out
   generation was retried.

Files were downloaded through `download_file`, then decoded from the MCP
`dataString` response with the configured Stitch API key. PNGs are 780×1768 px
(2× the 390 dp viewport). The generated HTML references Google Fonts; the PNGs
are self-contained.
