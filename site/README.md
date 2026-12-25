# Website

The product site: static pages, no build step, no dependencies. Everything it needs is in this
folder, so it can be dragged into Cloudflare Pages as it is.

```
site/
  index.html              the home page
  claude-code/ codex/ antigravity/ opencode/ agent-orchestrator/ ade/
                          one landing page each (index.html), for people searching for that
  styles.css              one stylesheet
  site.js                 platform detection and mobile menu
  particles.js            animated Patchwork cube
  Phosphor-LICENSE.txt    license for inline icons from assets/icons/
  _headers                Cloudflare Pages headers (CSP, cache lifetimes)
  robots.txt
  sitemap.xml             every page, for search engines; the deploy adds each page's <lastmod>
  img/og-<hash>.png       link preview card (1200x630), a capture of the home page hero
  fonts/                  Allo Latin variable webfont (weights 400 to 700) and its SIL Open Font License, self hosted
                          (its ROND axis is cut to 15 to 85, the range styles.css uses, to save 55 KB; the full
                          font is in the Git history if a page needs more)
```

## Landing pages

Each folder with an `index.html` is one page written by hand for one search, such as "Claude Code
GUI". They share `styles.css` and `site.js`, link to them from the root (`/styles.css`), and send
their download button to the home page's download section, so a release changes nothing in them.
Because of the root links, look at them through a local server rather than by opening the file:
`npx serve site`.

The header, the footer and its list of pages are repeated in every page. When one changes, change
it in all of them. A new page also goes in `sitemap.xml` and in each footer. Each page's FAQ is in
its `<head>` as well, as data for search engines; keep the two the same. What a page says about an
agent comes from what the app does with that agent's CLI.

## Deploy to Cloudflare Pages

One time, from the Cloudflare dashboard:

1. Workers & Pages → Create → Pages → **Upload assets**.
2. Name the project (for example `patchwork-site`), and upload the **contents of `site/`**, not the
   folder itself, so that `index.html` sits at the root.
3. Add the custom domain under the project's **Custom domains** tab. For `patchworkeditor.com`,
   point the apex at the Pages project. Cloudflare creates the record for you when the zone is on
   the same account.

The other way, from the command line, which redeploys in one command:

```sh
npx wrangler pages deploy site --project-name patchwork-site
```

Either way there is nothing to build: `site/` is already the deployable output. Uploading it does
not touch the releases, which live on GitHub.

## Downloads and deploys

The download links point at `https://github.com/PolarisPyra/Patchwork/releases/latest/download/<file>`,
which GitHub sends to that file on the newest published release. A release is published only once
all its files are on it (the three desktop builds and `Patchwork_android.apk`), so nothing changes
here when a version comes out. The APK link works from the first release that carries it.

The Site workflow (`.github/workflows/site.yml`) deploys `site/` to the `patchwork-site` Pages
project on every push to main that changes it. It needs two repository secrets, set once:

- `CLOUDFLARE_API_TOKEN`: a token with the **Account → Cloudflare Pages → Edit** permission.
- `CLOUDFLARE_ACCOUNT_ID`: the account the Pages project is on (`npx wrangler whoami` shows it).

Without the token the Site workflow fails and the page stays as it was.

`site.js` picks which of the four files the download button points at, from the visitor's
platform (the APK on Android), and falls back to the download section on an iPhone or an unknown
system.

Keep product screenshots out of the website and README while the app interface changes.

## Link preview image

X, Slack, Discord and the rest save a page's preview card for days and fetch the image again only
when its address changes. So the image is named for its content: `img/og-` and the first 8
characters of its SHA-256. To replace it, save the new 1200x630 capture, name it with
`sha256sum`, delete the old file, and point `og:image` and `twitter:image` on all seven pages
at the new name. The Site workflow fails a PR whose pages name a missing image or one whose name
does not match its content.

A card already shown for a page's address keeps its old title and text until the site's cache
of that address expires, about a week on X. Facebook's Sharing Debugger and LinkedIn's Post
Inspector fetch a page again on request; X has no such tool, so for an immediate new card there,
post an address it has not seen, such as `https://patchworkeditor.com/?s=x`.

## Before the domain changes

Update the canonical URLs and structured data on all seven pages if the domain changes.
