package me.majinnaibu.nextcloudfoldersync.data

/** Without encryption, anyone on the network can read the password. */
fun isUnencrypted(address: String): Boolean =
    address.trim().startsWith("http://", ignoreCase = true)
