# Argo CD deployment

The root Application manages the `strategy-game` namespace, TLS certificate,
GHCR pull secret, and signaling Application. The homelab cluster must already
have the `vault` ClusterSecretStore and `vault-issuer` ClusterIssuer configured.
The signaling Application reads the chart from the `deployment` branch and
does not auto-sync. The `Signaling pipeline` builds images from `main` and
`dev`; only on `main` does it publish the chart pinned to that image and sync
the signaling Application through the Argo CD API, waiting for the exact
revision to become `Synced` and `Healthy`. Non-main runs skip chart publication
and deployment.

From this repository root:

```bash
kubectl apply -f deploy/argocd/project.yaml
kubectl apply -f deploy/argocd/root.yaml
```

The GHCR pull secret uses Vault KV path `github/strategy-game-ghcr`, with
`username` and `token` properties. Store a classic GitHub personal access token
with `read:packages` access there.

Set GitHub repository secrets `ARGOCD_SERVER` (for example,
`https://argocd.example.com`) and `ARGOCD_AUTH_TOKEN` with permission to sync and
read the `strategy-game/signaling` application. To sync an already-published
revision manually, dispatch `Signaling pipeline` on `main` and provide its full
deployment-branch SHA as `deployment_revision`; the image build and chart
publication jobs are skipped.

The root Application loads its child from `deploy/argocd/strategy-game/`. The
child deploys the Helm chart from the root of the `deployment` branch.
