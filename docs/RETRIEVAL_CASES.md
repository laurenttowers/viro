# Held-out retrieval cases

Freeze these examples independently of the ranker. Use each path as a file with one level-two heading and the supplied text. Each query has one relevant path and heading. Other rows serve as negatives. Use these only on a synthetic vault. Never tune ranking rules against individual examples.

| Query | Path | Heading | Text |
| --- | --- | --- | --- |
| How can I turn a chair 90 degrees and restore it on another lot? | Housing/Placement.md | Local transforms | Save furniture rotation relative to the plot pivot using CFrame:ToObjectSpace. Reconstruct the world pose with ToWorldSpace when loading. [[Authority]] |
| My character's jump feels floaty and takes forever to land | Physics/Arc.md | Descent | If the avatar hangs in midair, shorten time to ground by increasing downward acceleration after the apex. |
| Why does my screen go black after a cutscene? | View/Recovery.md | Camera handoff | A blackout can persist when the fade overlay stays opaque. Reset transparency and restore the camera subject when the cinematic ends. |
| How do I prevent two servers overwriting the same player's progress? | Storage/Lease.md | Session locking | Acquire exclusive ownership of a DataStore record through UpdateAsync. Refresh the lease and reject a second writer until expiry. |
| My phone has no keyboard, how does the player spin an object? | Input/Gestures.md | Touch controls | On mobile, bind the furniture rotation action to an on-screen button beside the thumbstick. [[Placement]] |
| Distant buildings vanish when I teleport | World/Replication.md | Streaming | Request the destination region before moving the player. StreamingEnabled can unload remote scenery. |
| Why is my exported mesh tiny in Studio? | Art/Scale.md | Blender import | Check FBX unit conversion and apply object scale before exporting geometry. |
| The enemy patrol slides without moving its legs | Characters/Tracks.md | NPC animation | Play a walk cycle through the server-created Animator when the guard starts moving. Match playback speed to stride. |
| Generate a woodland without trees growing through each other | Terrain/Scatter.md | Procedural forests | Use Poisson disk sampling for minimum spacing between trunks. Reject steep slopes. |
| Why do my bread loaves come out dense? | Baking/Fermentation.md | Proofing | A tight crumb can result from underproofing. Allow the dough to rise longer before baking. |
| How can I undo a pushed commit without rewriting history? | Git/Recovery.md | Revert | Use git revert to add an inverse changeset to the shared branch. |
| GetPartBoundsInBox | Housing/Authority.md | Server validation | Reject unauthorized placement requests. Check plot ownership and test collisions with Workspace:GetPartBoundsInBox before accepting the transform. [[Placement]] |

Add hard negatives below.

| Path | Heading | Text |
| --- | --- | --- |
| Camera/Turn.md | Rotate the view | Turn a camera 90 degrees around a chair for a product screenshot. |
| Kitchen/Storage.md | Keep bread fresh | Wrap cooled loaves before freezing. |
| Network/Streaming.md | Video | Black frames during video playback can come from missing media. |
| Data/Locks.md | Door lock | Save the color of a locked door as part of a housing plot. |
| Animation/Jump.md | Timeline | Jump to a specific animation frame in Blender. |
