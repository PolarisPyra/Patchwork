{pass | fail: <why>}

| Check | Command | Result |
| --- | --- | --- |
| Format and lint | `just check` | {ok or the error} |
| Tests | `cargo test -p {crate}` | {ok or the failing tests} |
| The plan's check | {command or what was looked at} | {what was seen} |
