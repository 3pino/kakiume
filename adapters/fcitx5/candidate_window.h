// Kakiume's own candidate window for Wayland applications on KDE: a panel surface of
// zwp_input_panel_v1 on fcitx5's own connection (KWin shows it below the text being typed, or above
// it when there is no room), its shadow given to KWin. Elsewhere fcitx5's window shows the panel.
//
// fcitx5 dispatches the connection's events and flushes it; everything here runs on its main thread.
// fcitx5 takes the user data of a wl_surface that a pointer enters for its own object, so the window
// takes no pointer input and no listener is put on its surface.
#pragma once

#include <sys/mman.h>
#include <unistd.h>

#include <algorithm>
#include <cmath>
#include <cstring>
#include <map>
#include <memory>
#include <set>
#include <string>
#include <vector>

#include <dbus_public.h>
#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/dbus/bus.h>
#include <fcitx-utils/dbus/matchrule.h>
#include <fcitx-utils/dbus/message.h>
#include <fcitx-utils/dbus/variant.h>
#include <fcitx/addonmanager.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <wayland_public.h>

#include <wayland-client.h>

#include "fractional-scale-v1-client-protocol.h"
#include "input-method-unstable-v1-client-protocol.h"
#include "shadow-client-protocol.h"
#include "viewporter-client-protocol.h"

#include "candidate_paint.h"

namespace kakiume {

// The desktop's light or dark, as the portal gives it to fcitx5's own window.
class ColorScheme {
public:
    ColorScheme(fcitx::Instance* instance, std::function<void()> changed) : changed_(std::move(changed)) {
        auto* dbus = instance->addonManager().addon("dbus", true);
        if (!dbus) return;
        fcitx::dbus::Bus* bus = dbus->call<fcitx::IDBusModule::bus>();
        if (!bus) return;
        constexpr const char* kService = "org.freedesktop.portal.Desktop";
        constexpr const char* kPath = "/org/freedesktop/portal/desktop";
        constexpr const char* kSettings = "org.freedesktop.portal.Settings";
        match_ = bus->addMatch(
            fcitx::dbus::MatchRule(kService, kPath, kSettings, "SettingChanged",
                {"org.freedesktop.appearance", "color-scheme"}),
            [this](fcitx::dbus::Message& message) {
                std::string space, name;
                message >> space >> name;
                if (space == "org.freedesktop.appearance" && name == "color-scheme") read(message);
                return false;
            });
        auto call = bus->createMethodCall(kService, kPath, kSettings, "Read");
        call << "org.freedesktop.appearance" << "color-scheme";
        query_ = call.callAsync(5000000, [this](fcitx::dbus::Message& message) {
            if (!message.isError()) read(message);
            return true;
        });
    }
    bool dark() const { return dark_; }

private:
    void read(fcitx::dbus::Message& message) {
        fcitx::dbus::Variant value;
        message >> value;
        if (value.signature() == "v") value = value.dataAs<fcitx::dbus::Variant>();
        if (value.signature() != "u") return;
        const bool dark = value.dataAs<uint32_t>() == 1; // 1: prefer dark
        if (dark == dark_) return;
        dark_ = dark;
        changed_();
    }
    std::function<void()> changed_;
    bool dark_ = false;
    std::unique_ptr<fcitx::dbus::Slot> match_, query_;
};

// The window on one Wayland connection.
class PanelConnection {
public:
    PanelConnection(wl_display* display, const ColorScheme& scheme) : display_(display), scheme_(scheme) {
        static const wl_registry_listener listener = {
            [](void* data, wl_registry*, uint32_t name, const char* interface, uint32_t version) {
                static_cast<PanelConnection*>(data)->bind(name, interface, version);
            },
            [](void*, wl_registry*, uint32_t) {},
        };
        registry_ = wl_display_get_registry(display_);
        wl_registry_add_listener(registry_, &listener, this);
        wl_display_flush(display_);
    }
    PanelConnection(const PanelConnection&) = delete;
    PanelConnection& operator=(const PanelConnection&) = delete;
    ~PanelConnection() {
        hide();
        if (shadows_) {
            if (org_kde_kwin_shadow_manager_get_version(shadows_) >= ORG_KDE_KWIN_SHADOW_MANAGER_DESTROY_SINCE_VERSION)
                org_kde_kwin_shadow_manager_destroy(shadows_);
            else wl_proxy_destroy(reinterpret_cast<wl_proxy*>(shadows_));
        }
        if (scales_) wp_fractional_scale_manager_v1_destroy(scales_);
        if (viewporter_) wp_viewporter_destroy(viewporter_);
        if (panel_) zwp_input_panel_v1_destroy(panel_);
        if (shm_) wl_shm_destroy(shm_);
        if (compositor_) wl_compositor_destroy(compositor_);
        if (registry_) wl_registry_destroy(registry_);
    }

    // KWin lets only its input method see zwp_input_panel_v1; other compositors do not have it.
    bool ready() const { return compositor_ && shm_ && panel_; }

    bool show(const CandidateView& view) {
        if (!ready()) return false;
        view_ = view;
        return draw();
    }

    // Paints the shown view again (the scale or the colours changed).
    void redraw() {
        if (surface_) draw();
    }

    void hide() {
        if (!surface_) return;
        destroy_shadow();
        if (fractional_) wp_fractional_scale_v1_destroy(fractional_);
        if (viewport_) wp_viewport_destroy(viewport_);
        if (panel_surface_) zwp_input_panel_surface_v1_destroy(panel_surface_);
        wl_surface_destroy(surface_);
        fractional_ = nullptr;
        viewport_ = nullptr;
        panel_surface_ = nullptr;
        surface_ = nullptr;
        for (wl_buffer* buffer : buffers_) wl_buffer_destroy(buffer);
        buffers_.clear();
        wl_display_flush(display_);
    }

private:
    static constexpr int kMaxWidth = 960;

    void bind(uint32_t name, const char* interface, uint32_t version) {
        auto take = [&](const wl_interface& type, uint32_t wanted) {
            return wl_registry_bind(registry_, name, &type, (std::min)(version, wanted));
        };
        const std::string_view what(interface);
        if (what == wl_compositor_interface.name)
            compositor_ = static_cast<wl_compositor*>(take(wl_compositor_interface, 4));
        else if (what == wl_shm_interface.name) shm_ = static_cast<wl_shm*>(take(wl_shm_interface, 1));
        else if (what == zwp_input_panel_v1_interface.name)
            panel_ = static_cast<zwp_input_panel_v1*>(take(zwp_input_panel_v1_interface, 1));
        else if (what == wp_viewporter_interface.name)
            viewporter_ = static_cast<wp_viewporter*>(take(wp_viewporter_interface, 1));
        else if (what == wp_fractional_scale_manager_v1_interface.name)
            scales_ = static_cast<wp_fractional_scale_manager_v1*>(take(wp_fractional_scale_manager_v1_interface, 1));
        else if (what == org_kde_kwin_shadow_manager_interface.name)
            shadows_ = static_cast<org_kde_kwin_shadow_manager*>(take(org_kde_kwin_shadow_manager_interface, 2));
    }

    bool create_surface() {
        if (surface_) return true;
        surface_ = wl_compositor_create_surface(compositor_);
        if (!surface_) return false;
        // The pointer passes through.
        wl_region* nothing = wl_compositor_create_region(compositor_);
        wl_surface_set_input_region(surface_, nothing);
        wl_region_destroy(nothing);
        panel_surface_ = zwp_input_panel_v1_get_input_panel_surface(panel_, surface_);
        zwp_input_panel_surface_v1_set_overlay_panel(panel_surface_);
        // A buffer of any size shown at the window's size: needed for fractional scales.
        if (viewporter_ && scales_) {
            viewport_ = wp_viewporter_get_viewport(viewporter_, surface_);
            fractional_ = wp_fractional_scale_manager_v1_get_fractional_scale(scales_, surface_);
            static const wp_fractional_scale_v1_listener listener = {
                [](void* data, wp_fractional_scale_v1*, uint32_t scale) {
                    auto* self = static_cast<PanelConnection*>(data);
                    if (scale == 0 || self->scale_ == scale / 120.0) return;
                    self->scale_ = scale / 120.0;
                    self->redraw();
                },
            };
            wp_fractional_scale_v1_add_listener(fractional_, &listener, this);
        }
        return true;
    }

    // Shared memory for buffers: written once, then only the compositor reads it.
    struct Memory {
        int fd = -1;
        void* data = MAP_FAILED;
        size_t size = 0;
        wl_shm_pool* pool = nullptr;
        Memory(wl_shm* shm, size_t bytes) : size(bytes) {
            fd = memfd_create("kakiume-candidates", MFD_CLOEXEC);
            if (fd < 0 || ftruncate(fd, static_cast<off_t>(size)) != 0) return;
            data = mmap(nullptr, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
            if (data != MAP_FAILED) pool = wl_shm_create_pool(shm, fd, static_cast<int32_t>(size));
        }
        Memory(const Memory&) = delete;
        Memory& operator=(const Memory&) = delete;
        ~Memory() {
            if (pool) wl_shm_pool_destroy(pool);
            if (data != MAP_FAILED) munmap(data, size);
            if (fd >= 0) close(fd);
        }
    };

    bool draw() {
        const CandidateLayout layout(view_, kMaxWidth);
        const int width = layout.width(), height = layout.height();
        if (width <= 0 || height <= 2 * CandidateLayout::kBorder || !create_surface()) return false;
        const double scale = viewport_ ? scale_ : 1.0;
        const int pixel_width = (std::max)(1, static_cast<int>(std::lround(width * scale)));
        const int pixel_height = (std::max)(1, static_cast<int>(std::lround(height * scale)));
        const int stride = cairo_format_stride_for_width(CAIRO_FORMAT_ARGB32, pixel_width);
        Memory memory(shm_, static_cast<size_t>(stride) * pixel_height);
        if (!memory.pool) return false;
        cairo_surface_t* image = cairo_image_surface_create_for_data(static_cast<unsigned char*>(memory.data),
            CAIRO_FORMAT_ARGB32, pixel_width, pixel_height, stride);
        cairo_t* cr = cairo_create(image);
        cairo_scale(cr, static_cast<double>(pixel_width) / width, static_cast<double>(pixel_height) / height);
        layout.paint(cr, scheme_.dark() ? view_.style.dark : view_.style.light);
        cairo_destroy(cr);
        cairo_surface_destroy(image);
        wl_buffer* buffer = wl_shm_pool_create_buffer(memory.pool, 0, pixel_width, pixel_height, stride,
            WL_SHM_FORMAT_ARGB8888);
        static const wl_buffer_listener released = {
            [](void* data, wl_buffer* done) {
                if (static_cast<PanelConnection*>(data)->buffers_.erase(done)) wl_buffer_destroy(done);
            },
        };
        wl_buffer_add_listener(buffer, &released, this);
        buffers_.insert(buffer);

        if (viewport_) wp_viewport_set_destination(viewport_, width, height);
        wl_surface_attach(surface_, buffer, 0, 0);
        if (wl_surface_get_version(surface_) >= WL_SURFACE_DAMAGE_BUFFER_SINCE_VERSION)
            wl_surface_damage_buffer(surface_, 0, 0, pixel_width, pixel_height);
        else wl_surface_damage(surface_, 0, 0, width, height);
        update_shadow(width, height);
        wl_surface_commit(surface_);
        wl_display_flush(display_);
        return true;
    }

    void destroy_shadow() {
        if (shadow_) {
            if (org_kde_kwin_shadow_get_version(shadow_) >= ORG_KDE_KWIN_SHADOW_DESTROY_SINCE_VERSION)
                org_kde_kwin_shadow_destroy(shadow_);
            else wl_proxy_destroy(reinterpret_cast<wl_proxy*>(shadow_));
            shadow_ = nullptr;
        }
        for (wl_buffer* buffer : shadow_buffers_) wl_buffer_destroy(buffer);
        shadow_buffers_.clear();
        shadow_width_ = shadow_height_ = shadow_radius_ = 0;
    }

    // Gives KWin the shadow of a window of this size; it takes effect with the surface's next commit.
    void update_shadow(int width, int height) {
        const int radius = view_.style.radius;
        if (!shadows_ || (shadow_ && width == shadow_width_ && height == shadow_height_ && radius == shadow_radius_))
            return;
        const CandidateShadow picture = candidate_shadow(width, height, radius);
        const std::vector<ShadowTile> tiles = shadow_tiles(width, height);
        size_t bytes = 0;
        for (const ShadowTile& tile : tiles)
            if (tile.width > 0 && tile.height > 0) bytes += static_cast<size_t>(tile.width) * tile.height * 4;
        Memory memory(shm_, bytes);
        if (!memory.pool) return;
        org_kde_kwin_shadow* next = org_kde_kwin_shadow_manager_create(shadows_, surface_);
        std::vector<wl_buffer*> buffers;
        size_t offset = 0;
        using Attach = void (*)(org_kde_kwin_shadow*, wl_buffer*);
        // In the order of ShadowPart.
        static constexpr Attach attach[kShadowParts] = {org_kde_kwin_shadow_attach_left,
            org_kde_kwin_shadow_attach_top_left, org_kde_kwin_shadow_attach_top, org_kde_kwin_shadow_attach_top_right,
            org_kde_kwin_shadow_attach_right, org_kde_kwin_shadow_attach_bottom_right,
            org_kde_kwin_shadow_attach_bottom, org_kde_kwin_shadow_attach_bottom_left};
        for (int part = 0; part < kShadowParts; ++part) {
            const ShadowTile& tile = tiles[part];
            if (tile.width <= 0 || tile.height <= 0) continue;
            for (int y = 0; y < tile.height; ++y)
                std::memcpy(static_cast<char*>(memory.data) + offset + static_cast<size_t>(y) * tile.width * 4,
                    &picture.pixels[static_cast<size_t>(tile.y + y) * picture.width + tile.x],
                    static_cast<size_t>(tile.width) * 4);
            wl_buffer* buffer = wl_shm_pool_create_buffer(memory.pool, static_cast<int32_t>(offset), tile.width,
                tile.height, tile.width * 4, WL_SHM_FORMAT_ARGB8888);
            attach[part](next, buffer);
            buffers.push_back(buffer);
            offset += static_cast<size_t>(tile.width) * tile.height * 4;
        }
        org_kde_kwin_shadow_set_left_offset(next, wl_fixed_from_int(kShadowLeft));
        org_kde_kwin_shadow_set_top_offset(next, wl_fixed_from_int(kShadowTop));
        org_kde_kwin_shadow_set_right_offset(next, wl_fixed_from_int(kShadowRight));
        org_kde_kwin_shadow_set_bottom_offset(next, wl_fixed_from_int(kShadowBottom));
        org_kde_kwin_shadow_commit(next);
        destroy_shadow();
        shadow_ = next;
        shadow_buffers_ = std::move(buffers);
        shadow_width_ = width;
        shadow_height_ = height;
        shadow_radius_ = radius;
    }

    wl_display* display_;
    const ColorScheme& scheme_;
    wl_registry* registry_ = nullptr;
    wl_compositor* compositor_ = nullptr;
    wl_shm* shm_ = nullptr;
    zwp_input_panel_v1* panel_ = nullptr;
    wp_viewporter* viewporter_ = nullptr;
    wp_fractional_scale_manager_v1* scales_ = nullptr;
    org_kde_kwin_shadow_manager* shadows_ = nullptr;

    wl_surface* surface_ = nullptr;
    zwp_input_panel_surface_v1* panel_surface_ = nullptr;
    wp_viewport* viewport_ = nullptr;
    wp_fractional_scale_v1* fractional_ = nullptr;
    org_kde_kwin_shadow* shadow_ = nullptr;
    std::vector<wl_buffer*> shadow_buffers_;
    int shadow_width_ = 0, shadow_height_ = 0, shadow_radius_ = 0;
    std::set<wl_buffer*> buffers_; // Attached and not yet released.
    double scale_ = 1;             // The last one the compositor named.
    CandidateView view_;
};

// The window of the whole addon: one is shown at a time, for one input context.
class CandidateWindow {
public:
    explicit CandidateWindow(fcitx::Instance* instance)
        : instance_(instance), scheme_(instance, [this] {
              if (on_) on_->redraw();
          }) {
        wayland_ = instance_->addonManager().addon("wayland", true);
        if (wayland_) {
            // fcitx5 calls this at once for the connections it has already.
            created_ = wayland_->call<fcitx::IWaylandModule::addConnectionCreatedCallback>(
                [this](const std::string& name, wl_display* display, fcitx::FocusGroup*) {
                    connections_["wayland:" + name] = std::make_unique<PanelConnection>(display, scheme_);
                });
            closed_ = wayland_->call<fcitx::IWaylandModule::addConnectionClosedCallback>(
                [this](const std::string& name, wl_display*) {
                    const auto found = connections_.find("wayland:" + name);
                    if (found == connections_.end()) return;
                    if (on_ == found->second.get()) forget();
                    connections_.erase(found);
                });
        }
        auto on_context = [this](fcitx::Event& event) {
            if (static_cast<fcitx::InputContextEvent&>(event).inputContext() == shown_) hide();
        };
        watchers_.push_back(instance_->watchEvent(fcitx::EventType::InputContextFocusOut,
            fcitx::EventWatcherPhase::Default, on_context));
        watchers_.push_back(instance_->watchEvent(fcitx::EventType::InputContextDestroyed,
            fcitx::EventWatcherPhase::Default, on_context));
        // A panel that is no longer ours (fcitx5 reset it, another addon fills it): the compositor
        // shows one panel, so ours goes.
        watchers_.push_back(instance_->watchEvent(fcitx::EventType::InputContextFlushUI,
            fcitx::EventWatcherPhase::Default, [this](fcitx::Event& event) {
                auto& flush = static_cast<fcitx::InputContextFlushUIEvent&>(event);
                if (!shown_ || flush.component() != fcitx::UserInterfaceComponent::InputPanel) return;
                auto* ic = flush.inputContext();
                auto& panel = ic->inputPanel();
                if (!panel.customInputPanelCallback() && (ic == shown_ || !panel.empty())) hide();
            }));
    }

    // Whether this window shows the panel of `ic`: a Wayland application on a compositor with the
    // input panel protocol, which shows the preedit itself.
    bool usable(fcitx::InputContext* ic) const {
        if (ic->frontendName() != "wayland" || !ic->capabilityFlags().test(fcitx::CapabilityFlag::Preedit))
            return false;
        const auto found = connections_.find(ic->display());
        return found != connections_.end() && found->second->ready();
    }

    void show(fcitx::InputContext* ic, const CandidateView& view) {
        const auto found = connections_.find(ic->display());
        if (view.empty() || !ic->hasFocus() || found == connections_.end()) {
            hide();
            return;
        }
        if (on_ && on_ != found->second.get()) hide();
        if (!found->second->show(view)) {
            hide();
            return;
        }
        on_ = found->second.get();
        shown_ = ic;
    }

    void hide() {
        if (on_) on_->hide();
        forget();
    }

private:
    void forget() {
        on_ = nullptr;
        shown_ = nullptr;
    }

    fcitx::Instance* instance_;
    ColorScheme scheme_;
    fcitx::AddonInstance* wayland_ = nullptr;
    std::map<std::string, std::unique_ptr<PanelConnection>> connections_; // By fcitx5's display name.
    std::unique_ptr<fcitx::HandlerTableEntry<fcitx::WaylandConnectionCreated>> created_;
    std::unique_ptr<fcitx::HandlerTableEntry<fcitx::WaylandConnectionClosed>> closed_;
    std::vector<std::unique_ptr<fcitx::HandlerTableEntry<fcitx::EventHandler>>> watchers_;
    PanelConnection* on_ = nullptr;
    fcitx::InputContext* shown_ = nullptr; // Cleared before it dies (InputContextDestroyed).
};

} // namespace kakiume
