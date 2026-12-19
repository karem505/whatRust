# whatRust AppImage runtime environment hook (issue #227).
#
# Sourced by the AppRun the AppImage bundler generates, before the app starts.
# The AppImage bundles a WebKitGTK runtime built on Ubuntu, but it runs on every
# distro. Two host-specific things must come from the host, not the bundle:
#
# - CA certificates: the bundled GnuTLS/OpenSSL look for Debian's
#   /etc/ssl/certs/ca-certificates.crt. Fedora, openSUSE, Arch and NixOS keep
#   their trust store elsewhere, so probe the common locations and point
#   SSL_CERT_FILE / CURL_CA_BUNDLE / SSL_CERT_DIR at the first one found.
#   Without this every HTTPS request fails with "Unacceptable TLS certificate".
# - GStreamer plugins: WebKit uses GStreamer for voice notes (Ogg/Opus) and MP4
#   previews. Append the host plugin directory so codecs the distro ships are
#   found even when AppRun set GST_PLUGIN_SYSTEM_PATH to the bundle's path.
#
# Values already set by the user or distro are never overwritten.
# WHATRUST_SYSROOT exists only so tests can point the probe at a fake root;
# normal runs leave it empty.

whatrust_sysroot=${WHATRUST_SYSROOT:-}

whatrust_ca_bundle=
for whatrust_candidate in \
  /etc/ssl/certs/ca-certificates.crt \
  /etc/pki/tls/certs/ca-bundle.crt \
  /etc/ssl/certs/ca-bundle.crt \
  /etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem \
  /etc/ssl/ca-bundle.pem \
  /etc/ssl/cert.pem; do
  if [ -r "$whatrust_sysroot$whatrust_candidate" ]; then
    whatrust_ca_bundle=$whatrust_sysroot$whatrust_candidate
    break
  fi
done

if [ -n "$whatrust_ca_bundle" ]; then
  [ -n "${SSL_CERT_FILE:-}" ] || export SSL_CERT_FILE="$whatrust_ca_bundle"
  [ -n "${CURL_CA_BUNDLE:-}" ] || export CURL_CA_BUNDLE="$whatrust_ca_bundle"
fi
if [ -z "${SSL_CERT_DIR:-}" ] && [ -d "$whatrust_sysroot/etc/ssl/certs" ]; then
  export SSL_CERT_DIR="$whatrust_sysroot/etc/ssl/certs"
fi

# Append a directory to GStreamer's plugin search paths without duplicating it.
whatrust_add_gst_path() {
  whatrust_dir=$1
  if [ -n "${GST_PLUGIN_SYSTEM_PATH_1_0:-}" ]; then
    case ":$GST_PLUGIN_SYSTEM_PATH_1_0:" in
      *":$whatrust_dir:"*) ;;
      *) GST_PLUGIN_SYSTEM_PATH_1_0="$GST_PLUGIN_SYSTEM_PATH_1_0:$whatrust_dir" ;;
    esac
  else
    GST_PLUGIN_SYSTEM_PATH_1_0=$whatrust_dir
  fi
  if [ -n "${GST_PLUGIN_SYSTEM_PATH:-}" ]; then
    case ":$GST_PLUGIN_SYSTEM_PATH:" in
      *":$whatrust_dir:"*) ;;
      *) GST_PLUGIN_SYSTEM_PATH="$GST_PLUGIN_SYSTEM_PATH:$whatrust_dir" ;;
    esac
  else
    GST_PLUGIN_SYSTEM_PATH=$whatrust_dir
  fi
  export GST_PLUGIN_SYSTEM_PATH_1_0 GST_PLUGIN_SYSTEM_PATH
}

whatrust_multiarch=$(uname -m)-linux-gnu
for whatrust_dir in \
  "/usr/lib/$whatrust_multiarch/gstreamer-1.0" \
  /usr/lib64/gstreamer-1.0 \
  /usr/lib/gstreamer-1.0 \
  /usr/lib32/gstreamer-1.0; do
  if [ -d "$whatrust_sysroot$whatrust_dir" ]; then
    # GStreamer 1.x reads the versioned variable; some wrappers still set the
    # unversioned one, so keep both in sync.
    whatrust_add_gst_path "$whatrust_sysroot$whatrust_dir"
  fi
done

unset whatrust_sysroot whatrust_ca_bundle whatrust_candidate whatrust_multiarch \
  whatrust_dir
unset -f whatrust_add_gst_path
