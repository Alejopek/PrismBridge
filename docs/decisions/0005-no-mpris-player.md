# 5. The bridge adds no player to MPRIS

Accepted, 2026-12-29.

A player for the phone on the desktop's media controls would be handy. But Aeri already has one, and once paired for the live view it shows what the phone plays in its own window. A second player would show the same song twice, and media keys would have to guess which one is meant.

Widgets get everything from the local socket instead, see [the interface](../ipc.md). If it's asked for, a player that only exists while the phone plays and Aeri doesn't show it would be the way to do it.
