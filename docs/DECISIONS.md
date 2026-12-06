# Décisions du projet

Journal des décisions structurantes de ShopTaBouffe.

---

## 6 décembre 2026 — Fin du support Windows

**Décision :** la version Windows de l'application n'est plus développée ni
maintenue. Seules les versions **web (PWA)** et **Android** sont supportées et
livrées.

**Portée :**

- `rust-app/` reste dans le dépôt à titre d'archive : plus de correctifs, plus
  d'évolutions, plus de builds de release.
- La release `v1.0.19` est la **dernière** à contenir un binaire Windows
  (`ShopTaBouffe-Setup-1.0.19.exe`).
- Les prochaines releases ne publieront que l'APK Android (et le web via
  déploiement serveur).
- Toute nouvelle fonctionnalité est implémentée et testée sur **web + Android**
  uniquement.

**Raison :** concentrer l'effort sur les deux clients réellement utilisés.
