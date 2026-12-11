# Published API documentation

Any collection can be published as a documentation page that anyone with the link can read,
without an account. Use it for the people who call your API: another team, a partner, a client.

**Collection menu → Publish API documentation → Publish.** The link is copied. Unpublish turns
it off at once; publishing again makes a new link.

## What the page shows

- The collection, its folders and requests in order, with a search box and a side menu.
- Descriptions in Markdown: headings, lists, **bold**, *italic*, `code`, code blocks, links.
  Write them in each request's Docs tab; collection and folder descriptions come with what
  you import (Postman, OpenAPI).
- For every request: the URL, query parameters, headers, the body, which authorization it
  uses, and example requests in cURL, JavaScript and Python (readers pick the language once).
- Saved examples, as example responses with their status, headers and pretty-printed body.
- A **Download (Postman format)** button, so readers can import it into their own client.

The page updates itself as the collection changes: there is nothing to re-publish.

## Environment

Pick an environment in the publish dialog to fill in variables such as `{{baseUrl}}`. Only
**web addresses** (`http://`, `https://`, `ws://`, `wss://`) are used, and never a variable
marked secret or named like one (token, key, password, secret…). Every other variable is
listed by name for readers to set themselves.

## What stays private

Auth values, secret-looking headers and parameters (token, key, password, cookie…), variable
values other than web addresses, file contents and form-data files. Code samples show
placeholders such as `Bearer <token>` instead. Everything else in a request (URLs, bodies,
examples, descriptions) is visible, so keep real secrets in variables or the Vault, not typed
into bodies.

The page is marked `noindex`, so search engines don't list it, but anyone with the link can
open it.
