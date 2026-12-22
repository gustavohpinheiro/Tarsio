# Credits

Copyright (C) 2026 gustavohpinheiro.

Tarsio is free software (GPL-3.0-or-later) made by its maintainer (`gustavohpinheiro`) and contributors. This file
lists what is included from others. The full, generated list of libraries is in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Content and data

- **Tarsio ships no channels, playlists, streams or catalogs.** It is a neutral player: it only plays addresses the
  user adds, hosted by third parties.
- **Demo playlist** (`apps/tizen_web/demo/`): fictional live channels; films by the Blender Foundation under
  CC BY and public-domain films, referenced by title only; every poster and logo is original artwork generated for this
  project. Details and licenses: [apps/tizen_web/demo/CREDITS.md](apps/tizen_web/demo/CREDITS.md).
- **TMDB**: this product uses the TMDB API but is not endorsed or certified by TMDB. Metadata and images are
  provided by [TMDB](https://www.themoviedb.org/) only when the user enables the option, with their own API key or
  through a relay. The official TMDB logo in `apps/tizen_web/src/assets/brand/tmdb-logo.svg` was downloaded from
  <https://www.themoviedb.org/about/logos-attribution> and remains a trademark of TMDB.
- **IMDb**: information courtesy of IMDb (<https://www.imdb.com>). Used with permission. Ratings come from the
  [non-commercial datasets](https://data.imdb.com/non-commercial-datasets/), downloaded by each user for
  personal, non-commercial use; this project does not redistribute them.

## Brand and artwork

- The Tarsio name, mascot and icon (`marca/`) and the profile avatars (`apps/tizen_web/public/avatars/`) are original
  work of the project, released under the project license.
- Screenshots in `docs/images/` were taken with the demo playlist.

## Fonts

- **Nunito** (interface font): Copyright 2014 The Nunito Project Authors, SIL Open Font License 1.1
  (`apps/tizen_web/src/assets/fonts/OFL-Nunito.txt`).

## Android flavors (`foss` vs `gms`)

- **`foss`** builds with open-source, GPL-3.0-compatible dependencies only (Chromecast disabled).
- **`gms`** optionally adds Chromecast support using `androidx.media3:media3-cast` (Apache-2.0) and Google's
  proprietary `com.google.android.gms:play-services-cast-framework` (Android Software Development Kit License),
  enabled for project code via the GPLv3 section 7 additional permission in [`LICENSE-EXCEPTION`](LICENSE-EXCEPTION).

## Trademarks

Samsung, Tizen, Android, Android TV, Google Play, Google Cast/Chromecast, TMDB and IMDb are trademarks of their respective owners. Tarsio is
not affiliated with, endorsed or sponsored by them or by any IPTV provider.
