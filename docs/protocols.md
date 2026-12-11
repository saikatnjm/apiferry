# Beyond HTTP: gRPC, MQTT, WebSocket, Socket.IO, GraphQL subscriptions

All of these are in **New** and are saved in collections like any request. The server makes the
connection (the desktop app's built-in server does the same), so internal hosts work as they do
for HTTP requests, and no protocol library is added to the app you download.

## gRPC

1. **New → gRPC**. Enter the server, for example `localhost:50051`. Use `grpcs://host` (or
   `https://host`) for TLS.
2. Give Apiferry the service definition. If the server has **server reflection** turned on,
   leave **Service definition** empty. Otherwise paste the `.proto` file there. The well-known
   `google/protobuf/*` types work without pasting; paste your own imported files below the first.
3. Pick the method from the list. **Use example message** fills in a message with every field.
4. **Metadata** works like headers (`authorization`, `x-api-key`...). **Invoke**.

The response shows the status (`0 OK`, `5 NOT_FOUND`...), the time, each message as JSON,
and the response metadata and trailers. For client streaming and bidirectional streaming
methods, write the message as a JSON array: each element is sent as one message. Every message
the server streams back is listed once the call ends. **Settings** sets the deadline and
whether TLS certificates are checked.

JSON follows the protobuf JSON mapping: field names as in the `.proto` or in lowerCamelCase,
64-bit integers as strings, enums by name, `bytes` as base64, `Timestamp` as
`"2024-01-31T10:00:00Z"`, `Duration` as `"1.5s"`.

## MQTT

1. **New → MQTT**. Enter the broker: `mqtt://broker.local:1883`, or `mqtts://` for TLS
   (port 8883 by default).
2. **Topics**: the topics to subscribe to when you connect, one per line. `+` matches one
   level and `#` matches the rest.
3. **Settings**: client ID, username and password (they can use `{{variables}}`), and QoS.
4. **Connect**. Write a message, enter the topic to publish to, tick **Retain** if the broker
   should keep it for new subscribers, then **Send**.

Messages on subscribed topics appear in the log with their topic. MQTT 3.1.1 is spoken by the
server; it works with Mosquitto, EMQX, HiveMQ, AWS IoT (with a username and password),
RabbitMQ's MQTT plugin and others.

## GraphQL subscriptions

Write a `subscription { ... }` in a GraphQL request and press **Send**. Apiferry connects over
WebSocket to the same URL (`http` becomes `ws`), with the request's headers and auth, using
`graphql-transport-ws` (or the older `graphql-ws`, whichever the server picks). Each event is
added to the response as it arrives. **Cancel** ends the subscription.

## WebSocket and Socket.IO

See the app: **New → WebSocket** (`ws://`, `wss://`) and **New → Socket.IO** (v3 and v4 servers;
the URL path is the namespace, and the event name and Ack are next to the message).
