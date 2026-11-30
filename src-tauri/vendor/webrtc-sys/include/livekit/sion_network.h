#pragma once

#include <string>
#include <vector>

#include "rtc_base/network.h"
#include "rust/cxx.h"

namespace livekit_ffi {

// Politique ICE optionnelle du client GPUI : privilégier l'interface qui porte
// la route par défaut et écarter les ponts virtuels (Docker, libvirt, CNI…).
// Le drapeau est process-global et vaut false par défaut : le client Tauri
// garde exactement le comportement de BasicNetworkManager.
void set_prefer_default_route(bool enabled);

// Vrai pour une interface virtuelle (nom ou, sous Windows, description).
// Fonction pure, partagée par le NetworkManager et les tests Rust.
bool is_virtual_interface(rust::Str name, rust::Str description);

class SionNetworkManager : public webrtc::BasicNetworkManager {
 public:
  SionNetworkManager(const webrtc::Environment& env,
                     webrtc::SocketFactory* socket_factory,
                     webrtc::NetworkMonitorFactory* network_monitor_factory);
  ~SionNetworkManager() override;

  // Retourne les réseaux tels que BasicNetworkManager les voit, puis, si la
  // politique est active, filtre les interfaces virtuelles, remonte la
  // préférence de l'interface par défaut et la place en tête. Avec le drapeau
  // désactivé, la liste de base est renvoyée inchangée.
  std::vector<const webrtc::Network*> GetNetworks() const override;

 private:
  // GetNetworks est appelé sur le thread réseau, comme toutes les méthodes de
  // NetworkManager (voir rtc_base/network.h) : ce cache n'a pas besoin de verrou.
  mutable std::string last_summary_;
};

}  // namespace livekit_ffi
