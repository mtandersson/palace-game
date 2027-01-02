# Changelog

## [0.4.0](https://github.com/mtandersson/palace-game/compare/v0.3.1...v0.4.0) (2027-01-02)


### New features

* **game:** let the strongest player finish a deal ([fde6229](https://github.com/mtandersson/palace-game/commit/fde62297fb78b67ad0bae44af5f5d53bb7d05a6c)), refs [#61](https://github.com/mtandersson/palace-game/issues/61)
* share hand layout and stack rendering with Cardkit ([#67](https://github.com/mtandersson/palace-game/issues/67)) ([91b5ebe](https://github.com/mtandersson/palace-game/commit/91b5ebe0db4b6e742ba50b904094fbe9445adf19))


### Bug fixes

* **deps:** adapt SHA-256 verification and normalize dependency versions ([c97f3ed](https://github.com/mtandersson/palace-game/commit/c97f3ed29aceca956e49f104e82db533cfd03dde))

## [0.3.1](https://github.com/mtandersson/palace-game/compare/v0.3.0...v0.3.1) (2026-12-23)


### Bug fixes

* **ui:** make draws clear and offer a new game ([88edc9e](https://github.com/mtandersson/palace-game/commit/88edc9ebaef5141e20f20109730fbd9c8b70f807))

## [0.3.0](https://github.com/mtandersson/palace-game/compare/v0.2.0...v0.3.0) (2026-12-22)


### New features

* **counting:** show face-down odds on your own cards only when needed ([8863e92](https://github.com/mtandersson/palace-game/commit/8863e92d5df7618eaa1f78a7b003d2368043242b))
* **neural:** play Standard with the trained round eight opponent ([94e2f20](https://github.com/mtandersson/palace-game/commit/94e2f20dfc6799c1a2a59511fe3d0cd826fbce3f))
* **neural:** select a dedicated opponent for Standard rules ([f286ed2](https://github.com/mtandersson/palace-game/commit/f286ed2b194e4ca568e7488165ab3269acd92879))
* show the computer's whole move and the pile by move ([0057393](https://github.com/mtandersson/palace-game/commit/00573931e883dea5f94b97deba397d37e8aab24d))
* **standard:** add a Medium opponent between Easy and Neural ([3634464](https://github.com/mtandersson/palace-game/commit/3634464b687e27c62ea7db894713ef9fa2e54f4a))
* **standard:** let players autoplay their only legal move ([1378ead](https://github.com/mtandersson/palace-game/commit/1378eade843d94eb73ae42d57038f85e5efd0623))
* **standard:** offer the retrained neural opponent as Hard ([#16](https://github.com/mtandersson/palace-game/issues/16)) ([d750fd1](https://github.com/mtandersson/palace-game/commit/d750fd179891fae9030cf93d5af0ad07bd8f3ed6))
* **standard:** use endgame moves and show expected points ([e9e29e2](https://github.com/mtandersson/palace-game/commit/e9e29e22ad87ba3f314d75a8be78d39fefb74fa2))


### Bug fixes

* **animation:** let visible computer cards glide to the pile ([8cb0fe6](https://github.com/mtandersson/palace-game/commit/8cb0fe6883bd48241e4ee1badf1ff79719c7a4c8))
* **rules:** draw repeated Standard endgames after the stock runs out ([ea3347c](https://github.com/mtandersson/palace-game/commit/ea3347ce0324c9c35210881954fc9058ddd1c867))
* **setup:** keep Standard stacks on their three slots and refill on matches ([0b75aa4](https://github.com/mtandersson/palace-game/commit/0b75aa40600aca7f465ae6f3913bad69be3d0c7c))
* **setup:** show only available opponents and keep Standard setup manual ([c546c81](https://github.com/mtandersson/palace-game/commit/c546c81ca12ee3e759cc2d4b9dd057e2a1c51215))

## [0.2.0](https://github.com/mtandersson/palace-game/compare/v0.1.0...v0.2.0) (2026-12-19)


### New features

* **bot:** download the House move table on first launch ([e5f389d](https://github.com/mtandersson/palace-game/commit/e5f389d95a1b45f5bfe05ec1a1e18391346f7d09))
* display stored endgame score ([a439cfb](https://github.com/mtandersson/palace-game/commit/a439cfbf499534128f5f1708f88094a2f8120b02))
* Neural opponent trained by self-play ([fc10969](https://github.com/mtandersson/palace-game/commit/fc109692ac74a58687a793fbda430cd02f525940))
* **setup:** move individual House cards and animate auto draw in both modes ([f41623a](https://github.com/mtandersson/palace-game/commit/f41623ad1305c9e6d6fc72143d89c8146012f0e6))
* show the Palace icon on macOS, Windows and in the game window ([2984267](https://github.com/mtandersson/palace-game/commit/2984267d81ada03532b0a3aeb5c1ed29e84fa767))
* stronger Neural opponent with 4 cards per row ([#4](https://github.com/mtandersson/palace-game/issues/4)) ([744f963](https://github.com/mtandersson/palace-game/commit/744f9633aedcb796811227b103a001918263c086))

## 0.1.0 (2026-12-17)


### New features

* add Palace desktop card game ([0ef7fb3](https://github.com/mtandersson/palace-game/commit/0ef7fb343615197a4433a06e73eaff66c6da574c))
