# Argo CD deployment

The root Application manages the `strategy-game` namespace, TLS certificate,
GHCR pull secret, and signaling Application. The homelab cluster must already
have the `vault` ClusterSecretStore and `vault-issuer` ClusterIssuer configured.
After the image build succeeds, `Publish signaling chart` copies the Helm chart
to the `deployment` branch and pins its image tag to that build's SHA. The
signaling Application reads the chart from that branch and does not auto-sync.
Builds from `main` and `dev` are supported; `dev` publishes its own branch and
SHA image tags for test deployments.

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
read the `strategy-game/signaling` application. To deploy, run
`Sync and validate signaling` with the deployment-branch revision reported by
`Publish signaling chart`. That workflow requests the Argo sync through its API
and waits for the exact revision to become `Synced` and `Healthy`.

The root Application loads its child from `deploy/argocd/strategy-game/`. The
child deploys the Helm chart from the root of the `deployment` branch.
