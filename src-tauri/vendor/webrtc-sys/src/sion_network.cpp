#include "livekit/sion_network.h"

#include <algorithm>
#include <atomic>
#include <cctype>
#include <initializer_list>
#include <string>
#include <string_view>
#include <vector>

#include "rtc_base/logging.h"
#include "webrtc-sys/src/sion_network.rs.h"

namespace livekit_ffi {
namespace {

// Libwebrtc plafonne la préférence réseau à 127 : elle forme les 8 bits hauts
// de la préférence locale d'un candidat ICE (Candidate::GetPriority,
// network_adapter_preference << 8) et doit rester sous 0x10000 avec la
// préférence d'adresse et celle des serveurs TURN.
constexpr int kHighestNetworkPreference = 127;

// Drapeau process-global : désactivé par défaut, donc le client Tauri garde le
// comportement exact de BasicNetworkManager. GPUI l'active au démarrage.
std::atomic<bool> g_prefer_default_route{false};

// Ponts et interfaces virtuelles connus. On ne liste volontairement ni tun*,
// ni wg*, ni tailscale* : si la route par défaut passe par un VPN, cette
// interface *est* l'interface par défaut et doit rester candidate.
constexpr std::string_view kVirtualNamePrefixes[] = {
    "docker", "br-",   "veth",   "virbr", "vboxnet", "vmnet", "lxcbr",
    "lxdbr",  "podman", "cni",   "flannel", "cali",  "vnet",  "kube",
};

std::string AsciiLower(std::string_view value) {
  std::string lowered(value);
  std::transform(lowered.begin(), lowered.end(), lowered.begin(),
                 [](unsigned char c) { return static_cast<char>(std::tolower(c)); });
  return lowered;
}

bool ContainsAny(std::string_view value,
                 std::initializer_list<std::string_view> needles) {
  return std::any_of(needles.begin(), needles.end(),
                     [value](std::string_view needle) {
                       return value.find(needle) != std::string_view::npos;
                     });
}

// Noms uniques, dans l'ordre d'apparition : plusieurs objets Network peuvent
// représenter la même interface (IPv4 et IPv6 ont des préfixes distincts).
std::string JoinNames(const std::vector<const webrtc::Network*>& networks) {
  std::vector<std::string> names;
  for (const webrtc::Network* network : networks) {
    if (std::find(names.begin(), names.end(), network->name()) == names.end()) {
      names.push_back(network->name());
    }
  }
  std::string joined;
  for (const std::string& name : names) {
    if (!joined.empty()) {
      joined += ",";
    }
    joined += name;
  }
  return joined;
}

// L'interface par défaut est celle qui porte l'adresse locale utilisée pour
// joindre Internet (GetDefaultLocalAddress). Un même réseau peut exposer
// plusieurs adresses (IPv4 et IPv6), d'où la comparaison sur toute la liste.
bool CarriesAddress(const webrtc::Network& network, const webrtc::IPAddress& ip) {
  for (const webrtc::InterfaceAddress& address : network.GetIPs()) {
    if (static_cast<const webrtc::IPAddress&>(address) == ip) {
      return true;
    }
  }
  return false;
}

}  // namespace

void set_prefer_default_route(bool enabled) {
  g_prefer_default_route.store(enabled, std::memory_order_relaxed);
}

bool is_virtual_interface(rust::Str name, rust::Str description) {
  const std::string lowered_name =
      AsciiLower(std::string_view(name.data(), name.size()));
  for (std::string_view prefix : kVirtualNamePrefixes) {
    if (lowered_name.size() >= prefix.size() &&
        std::string_view(lowered_name).compare(0, prefix.size(), prefix) == 0) {
      return true;
    }
  }
#if defined(_WIN32)
  // Windows nomme les interfaces par GUID ; c'est la description qui porte le
  // type d'adaptateur (« Hyper-V Virtual Ethernet Adapter », « VMware… »).
  const std::string lowered_description =
      AsciiLower(std::string_view(description.data(), description.size()));
  return ContainsAny(lowered_description,
                     {"vethernet", "hyper-v", "virtualbox", "vmware"});
#else
  return false;
#endif
}

SionNetworkManager::SionNetworkManager(
    const webrtc::Environment& env,
    webrtc::SocketFactory* socket_factory,
    webrtc::NetworkMonitorFactory* network_monitor_factory)
    : webrtc::BasicNetworkManager(env, socket_factory, network_monitor_factory) {}

SionNetworkManager::~SionNetworkManager() = default;

std::vector<const webrtc::Network*> SionNetworkManager::GetNetworks() const {
  std::vector<const webrtc::Network*> base =
      webrtc::BasicNetworkManager::GetNetworks();

  // Drapeau désactivé : aucune modification, Tauri se comporte comme avant.
  if (!g_prefer_default_route.load(std::memory_order_relaxed)) {
    return base;
  }

  std::vector<const webrtc::Network*> filtered;
  std::vector<const webrtc::Network*> ignored;
  for (const webrtc::Network* network : base) {
    if (is_virtual_interface(network->name(), network->description())) {
      ignored.push_back(network);
    } else {
      filtered.push_back(network);
    }
  }

  // Ne jamais couper la connectivité : si tout est virtuel (machine dont la
  // seule route passe par un pont), on rend la liste complète.
  if (filtered.empty()) {
    filtered = base;
    ignored.clear();
  }

  webrtc::IPAddress default_ipv4;
  webrtc::IPAddress default_ipv6;
  const bool has_ipv4 = GetDefaultLocalAddress(AF_INET, &default_ipv4);
  const bool has_ipv6 = GetDefaultLocalAddress(AF_INET6, &default_ipv6);
  auto is_default = [&](const webrtc::Network* network) {
    return (has_ipv4 && CarriesAddress(*network, default_ipv4)) ||
           (has_ipv6 && CarriesAddress(*network, default_ipv6));
  };

  // L'interface par défaut peut avoir été écartée (route par défaut sur un
  // pont Docker) : on la garde pour le journal, même si elle n'est plus dans
  // la liste rendue.
  std::vector<const webrtc::Network*> default_in_base;
  for (const webrtc::Network* network : base) {
    if (is_default(network)) {
      default_in_base.push_back(network);
    }
  }

  std::vector<const webrtc::Network*> preferred;
  std::vector<const webrtc::Network*> fallback;
  int highest_fallback_preference = -1;
  for (const webrtc::Network* network : filtered) {
    if (is_default(network)) {
      preferred.push_back(network);
    } else {
      fallback.push_back(network);
      highest_fallback_preference =
          std::max(highest_fallback_preference, network->preference());
    }
  }

  if (!preferred.empty()) {
    int target = kHighestNetworkPreference;
    if (!fallback.empty()) {
      target = std::min(kHighestNetworkPreference,
                        highest_fallback_preference + 1);
      // MergeNetworkList recalcule les préférences (127, 126, …) à chaque mise
      // à jour du réseau : le maximum est donc déjà 127 et « max + 1 » sature.
      // On abaisse d'un cran le secours qui occupait le sommet pour que
      // l'interface par défaut reste strictement devant lui.
      if (target <= highest_fallback_preference) {
        for (const webrtc::Network* network : fallback) {
          if (network->preference() >= kHighestNetworkPreference) {
            const_cast<webrtc::Network*>(network)->set_preference(
                kHighestNetworkPreference - 1);
          }
        }
        target = kHighestNetworkPreference;
      }
    }
    for (const webrtc::Network* network : preferred) {
      // const_cast assumé : GetNetworks est const, mais les objets Network
      // appartiennent au NetworkManager (networks_map_) et leur préférence est
      // un cache réécrit par MergeNetworkList sur le thread réseau. On est sur
      // ce thread, avant que le port allocator ne lise la valeur.
      const_cast<webrtc::Network*>(network)->set_preference(target);
    }
  }

  // L'interface par défaut d'abord, les autres réseaux physiques ensuite :
  // ils restent des candidats ICE de secours, à priorité plus basse.
  std::vector<const webrtc::Network*> result;
  result.reserve(filtered.size());
  result.insert(result.end(), preferred.begin(), preferred.end());
  for (const webrtc::Network* network : fallback) {
    result.push_back(network);
  }

  const std::string defaults =
      default_in_base.empty() ? "aucune" : JoinNames(default_in_base);
  const std::string backups = fallback.empty() ? "aucune" : JoinNames(fallback);
  const std::string rejected = ignored.empty() ? "aucune" : JoinNames(ignored);
  std::string summary = "[Sion][réseau] interface par défaut: " + defaults +
                        " ; secours: " + backups +
                        " ; ignorées (virtuelles): " + rejected;
  if (summary != last_summary_) {
    last_summary_ = std::move(summary);
    // LS_WARNING : les INFO de libwebrtc ne traversent pas son filtre par
    // défaut ni le puits de journal de GPUI. Le préfixe [Sion][réseau] est
    // reclassé en info côté application.
    RTC_LOG(LS_WARNING) << last_summary_;
  }

  return result;
}

}  // namespace livekit_ffi
