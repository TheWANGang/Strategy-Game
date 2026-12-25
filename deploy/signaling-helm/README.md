# Signaling Helm chart

Install the chart from the repository root:

```bash
helm upgrade --install signaling deploy/signaling-helm \
  --namespace strategy-game --create-namespace
```

The chart uses `ghcr.io/thewangang/strategy-game-signaling:latest` by default.
The image workflow also publishes immutable `sha-<commit>` tags; set
`image.tag` to one of those tags for a reproducible deployment. If the GHCR
package is private, configure an image pull secret:

```yaml
imagePullSecrets:
  - name: ghcr-pull-secret
```

The service defaults to an internal `ClusterIP` on port 9000. To expose it
externally, enable the ingress and configure its host, ingress class, and TLS
secret, or use a `LoadBalancer` service and terminate TLS separately. The
signaling process speaks plain WebSocket; an ingress should terminate TLS and
forward WebSocket upgrades for clients using `wss://`.

Kubernetes readiness and liveness probes use the lightweight `/healthz` HTTP
endpoint on the metrics port, rather than opening an incomplete WebSocket
handshake on the signaling port.

This server keeps peer membership in memory. Keep `replicaCount` at `1` unless
the server is changed to share state across replicas. The deployment uses a
`RollingUpdate` strategy with no surge to avoid overlapping signaling pods.
With one replica, an update briefly interrupts connections while the new pod
starts. `revisionHistoryLimit: 2` retains the active ReplicaSet plus up to two
previous ReplicaSets after rollout cleanup.

The Argo CD `signaling` Application definition is in
[`../argocd/strategy-game/signaling.yaml`](../argocd/strategy-game/signaling.yaml);
the root app-of-apps is in [`../argocd/root.yaml`](../argocd/root.yaml).
