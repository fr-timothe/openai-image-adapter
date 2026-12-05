# openai-image-adapter

A small server that speaks the OpenAI Images API and runs each request on
an asynchronous image provider. Apps that only know OpenAI (Lumiverse,
SillyTavern, scripts) can then use models such as Seedream 5.5 on
[WaveSpeed](https://wavespeed.ai) and [Kie.ai](https://kie.ai).

The providers work by task: submit a job, get an id, poll until it ends.
The adapter does that for the caller and returns the image in one answer,
as `b64_json` (default) or `url`.

## Routes

| Route | What it does |
|---|---|
| `POST /v1/images/generations` | Text to image (JSON body). |
| `POST /v1/images/edits` | Image to image (multipart, `image` or `image[]` parts). |
| `GET /v1/models` | The models of the catalog. |
| `GET /health` | `ok`, for health checks. |

The same routes also answer without the `/v1` prefix.

## Models

| Model id | Provider | Text to image | Image to image |
|---|---|---|---|
| `wavespeed/seedream-v5.5` | WaveSpeed | `bytedance/seedream-v5.5` | `bytedance/seedream-v5.5/edit` |
| `kie/seedream-5.5` | Kie.ai | `seedream/5-5-text-to-image` | `seedream/5-5-image-to-image` |

A request with source images uses the image-to-image endpoint; without,
text to image.

How fields are filled, in order (a later step wins):

1. The model's `defaults` for the mode (`models.json`).
2. `prompt`.
3. `size` (`1536x1024`): turned into the closest aspect ratio the model
   accepts and the smallest resolution step that holds the longest side.
   `auto` or no size: nothing is set, so an edit keeps its source ratio.
   A size that is not `WxH` (Kie's `3K`) is sent as `size`, as is.
4. Every field that is not an OpenAI one, as is. With Lumiverse, put
   provider fields such as `{"resolution": "3k"}` (WaveSpeed) or
   `{"size": "3K"}` (Kie) in the connection's raw request override.

A `mask` part is ignored: these models do not take one.

Source images go to WaveSpeed inline as data URLs. Kie.ai only takes
public URLs, so the adapter first uploads them with Kie's file upload API
(files deleted by Kie after 24 hours).

### Adding a model

No code is needed for another model on these two providers: write a JSON
array in the format of [`models.json`](models.json), mount it, and set
`MODELS_FILE` to its path. An entry with an existing id replaces the
built-in one.

## API keys

Two ways, per provider:

- **Key in the adapter.** Set `WAVESPEED_API_KEY` and `KIE_API_KEY`. The
  caller's bearer token is then ignored, so one connection in the app
  reaches every model.
- **Key in the app.** Leave the variable empty; the app sends the
  provider key as its bearer token and the adapter forwards it. Use one
  connection per provider.

Set `ADAPTER_TOKEN` to require that token from callers (every route
but `/health`); the keys must then be in the adapter. Without it,
anyone who can reach the port can spend the keys set in the adapter: do
not publish the port beyond the apps that need it.

The adapter does not log keys or prompts. It logs provider error
messages, which may quote the prompt.

## Settings

| Variable | Default | Meaning |
|---|---|---|
| `PORT` | `8080` | Listening port. |
| `WAVESPEED_API_KEY`, `KIE_API_KEY` | empty | Provider keys (see above). |
| `ADAPTER_TOKEN` | empty | Bearer token callers must send. |
| `POLL_INTERVAL_MS` | `2000` | Time between status checks. |
| `MAX_WAIT_SECS` | `280` | Deadline of a whole job: uploads, polling, download (Lumiverse stops at 300 s). |
| `MODELS_FILE` | empty | Extra models (JSON). |
| `PROMPT_STYLE` | empty | Replaces every prompt line that starts with `Style:` (see below). |
| `EDIT_PROMPT_PREFIX` | empty | Put before the prompt of a job that has source images. |
| `WAVESPEED_BASE_URL` | `https://api.wavespeed.ai` | Provider API. |
| `KIE_BASE_URL` | `https://api.kie.ai` | Provider API. |
| `KIE_UPLOAD_BASE_URL` | `https://kieai.redpandaai.co` | Kie file upload API. |
| `RUST_LOG` | `info` | Log level. |

## Run with Docker

The image is built from this repository; there is no registry image.
[`compose.yaml`](compose.yaml) is a standalone stack. To serve an app in
another Compose project, copy the service into that project instead, and
make the app depend on it:

```yaml
services:
  lumiverse:
    # ... the app's own settings ...
    depends_on:
      image-adapter:
        condition: service_started

  image-adapter:
    build: https://github.com/fr-timothe/openai-image-adapter.git#v0.2.0
    image: openai-image-adapter:0.2.0
    restart: unless-stopped
    read_only: true
    cap_drop: [ALL]
    security_opt: [no-new-privileges:true]
    environment:
      WAVESPEED_API_KEY: ${WAVESPEED_API_KEY:-}
      KIE_API_KEY: ${KIE_API_KEY:-}
```

The app then reaches `http://image-adapter:8080/v1` over the project's
network. With no `ports:` entry, nothing outside that network reaches the
adapter: not the host's LAN, not the internet, not other Compose
projects. Do not add a port or a reverse-proxy route; the adapter still
reaches the providers, as outbound traffic is not blocked.

`service_started` rather than `service_healthy`: the app only calls the
adapter when it makes an image, so a broken adapter must not stop the
app from starting.

## Use from Lumiverse

Image generation connection:

- Provider: **OpenAI**.
- API URL: `http://image-adapter:8080/v1`.
- API key: the provider key; any text if the keys are in the adapter;
  `ADAPTER_TOKEN` if it is set.
- Model: `wavespeed/seedream-v5.5` or `kie/seedream-5.5`.

Add source images (uploads, character or persona avatar) to run an edit.

### Scene tool style

Lumiverse's **Scene tool** mode ends every prompt with a hard-coded
`Style: anime, detailed, high quality, vibrant colors.` line. It is also
the only mode where auto-generation waits for the scene to change, so
replace that line here rather than leave the mode:

```yaml
    environment:
      PROMPT_STYLE: "Style: photorealistic photograph, 35mm lens, natural light, realistic skin texture."
      EDIT_PROMPT_PREFIX: "Keep the face, hair and identity of the person in the reference image."
```

A prompt with no `Style:` line, such as one written in Custom prompt
mode, keeps its own style. The prefix is added only when the request
carries source images.

## Development

```sh
cargo test
cargo run
```

The tests run the adapter against fake WaveSpeed and Kie servers.

## License

MIT, see [LICENSE](LICENSE).
