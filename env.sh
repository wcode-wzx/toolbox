# Source from the root of this checkout before cargo commands:
#   . ./env.sh
# The default MacOSX27.0.sdk on this machine declares arm64e.x1
# architectures the local linker cannot parse (tapi: unknown architecture),
# so pin the installed 26.5 SDK like the Frameport project does.
if [ -d /Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk ]; then
  export SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk
fi

export GOCACHE="${GOCACHE:-$PWD/target/go-cache}"
