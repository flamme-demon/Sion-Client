//! Politique ICE optionnelle du client GPUI : privilégier l'interface qui
//! porte la route par défaut et écarter les ponts virtuels (Docker, libvirt,
//! CNI…). Désactivée par défaut ; le client Tauri ne l'active jamais.

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    unsafe extern "C++" {
        include!("livekit/sion_network.h");

        /// Active ou désactive la politique pour tout le processus. À appeler
        /// avant la création de la première salle LiveKit.
        fn set_prefer_default_route(enabled: bool);

        /// Vrai pour une interface virtuelle (nom, ou description sous
        /// Windows). Fonction pure, identique à celle du NetworkManager.
        fn is_virtual_interface(name: &str, description: &str) -> bool;
    }
}

#[cfg(test)]
mod tests {
    use super::ffi::is_virtual_interface;

    #[test]
    fn les_ponts_virtuels_sont_reconnus() {
        for name in [
            "docker0",
            "br-d8d2e00c3179",
            "veth1a2b",
            "virbr0",
            "lxdbr0",
            "vboxnet0",
            "vmnet8",
            "podman0",
            "cni0",
            "flannel.1",
            "cali1234567890",
            "vnet0",
            "kube-ipvs0",
        ] {
            assert!(is_virtual_interface(name, ""), "{name} doit être virtuelle");
        }
    }

    #[test]
    fn les_interfaces_physiques_et_vpn_restent_candidates() {
        for name in ["enp2s0f1", "wlp3s0", "eth0", "wg0", "tun0", "tailscale0"] {
            assert!(
                !is_virtual_interface(name, ""),
                "{name} ne doit pas être écartée"
            );
        }
    }
}
