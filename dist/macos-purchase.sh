# The Mac App Store purchase. The uploaded package follows this file,
# and nothing else decides.
#
# PURCHASE=0: the package links no StoreKit, names no product and locks
# nothing. The TIFF and the negative are free.
# PURCHASE=1: they are the non-consumable ch.bojovic.mimizanlab.fullres,
# the one the iPhone sells. Set GRANTED_THROUGH to the last version that
# shipped with the purchase off. That version and every earlier Mac App
# Store download keep the TIFF and the negative; the receipt names the
# version first downloaded. The version that sells is a newer one.
#
# While the purchase is off, GRANTED_THROUGH covers the version in
# Cargo.toml, so a version that went out free is not forgotten.
# The receipt is read on macOS 13 and later.
PURCHASE=0
GRANTED_THROUGH=0.99.14
