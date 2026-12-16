# Second retrieval evaluation

Twelve questions frozen separately from the original evaluation before testing the revised release. One relevant note per question. Use this set as a separate corpus.

| Query | Path | Heading | Text |
| --- | --- | --- | --- |
| A player receives two rewards for buying one product | Shop/Receipts.md | Idempotent grants | Record PurchaseId before crediting currency. ProcessReceipt may be retried. A duplicate transaction must return the stored result. [[Credits]] |
| Why does my character snap backwards on a moving platform? | Physics/Authority.md | Rubber banding | A moving deck may jitter under a passenger when simulation ownership jumps between clients. Assign a stable network owner. |
| How do I stop a car from tunneling through thin walls? | Racing/Sweep.md | Continuous collision | Cast from the previous vehicle position to the next one to detect barriers missed between physics ticks. |
| The music restarts every time I die | Audio/Persistence.md | Respawn | Parent background soundtrack playback to SoundService instead of the transient avatar so it survives character replacement. |
| What is the safest way to give a visitor temporary edit rights? | Housing/Guest.md | Scoped permission | A homeowner can delegate construction access until the guest leaves. Revoke it on disconnect and check each placement on the server. [[Furniture]] |
| BindToRenderStep | View/Timing.md | Render order | Use RunService:BindToRenderStep with a priority after the default camera to apply a small view offset. |
| The same button fires more times each time I open the panel | UI/Lifetime.md | Listener cleanup | Disconnect old Activated connections before rebuilding the menu. Accumulated subscriptions lead to duplicate callbacks. |
| How do I make a wide table fit on a printed page? | Reports/Layout.md | Landscape printing | Switch to horizontal paper orientation and scale the worksheet to one sheet across. Leave the height unrestricted. |
| The first few words are missing from the recording | Studio/Gate.md | Clipped speech | A slow noise gate attack can silence initial syllables. Shorten the opening time or add lookahead. |
| How can I move a database column to a new name without downtime? | DB/Migration.md | Expand and contract | Add a replacement field, dual-write values, backfill older rows, then switch readers before removing the original. |
| Why is the foliage shimmering in the distance? | Art/Mips.md | Texture filtering | Reduce aliasing on faraway leaf textures with mipmaps and alpha coverage preservation. |
| How do I bring wilted herbs back to life? | Kitchen/Leaves.md | Revive greens | Limp cilantro can regain crispness after a brief soak in cold water. |

| Path | Heading | Text |
| --- | --- | --- |
| Shop/Credits.md | Reward badges | Award a badge when a player completes two levels. [[Receipts]] |
| Housing/Furniture.md | Edit controls | Rotate a visitor chair with the edit button. |
| Camera/Render.md | RenderStepped | A camera shake effect can run each frame on RenderStepped. |
| UI/Buttons.md | Open panel | Draw a close button on top of the shop panel and increase the font size. |
| Audio/Loop.md | Restart music | Press the music icon twice to restart a track manually. |
| Reports/Columns.md | Column names | Use short column names to make the export fit in a table. |
| Art/Leaves.md | Foliage placement | Scatter leaves on the surface of terrain in patches. |
