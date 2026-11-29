# Copied from the owner's zammad-export (dev/bootstrap.rb, MIT, see LICENSE-zammad-export), extended
# for Shale's test stack (ZAM-088, ZAM-090).
# Runs inside the Zammad rails container (zammad-env.sh). Prepares a fresh instance: finishes the setup
# wizard, adds an admin + API token, a dummy outgoing mail address, and the user attribute of the seed
# (made with the object manager, as an administrator would: its name must not end in `_id`, Zammad
# refuses that).
UserInfo.current_user_id = 1
Setting.set("system_init_done", true)
Setting.set("fqdn", ENV.fetch("ZAMMAD_FQDN", "localhost:18095"))
Setting.set("http_type", "http")

admin = User.find_by(email: "admin@example.com") || User.create!(
  login: "admin@example.com", email: "admin@example.com", firstname: "Archive", lastname: "Admin",
  active: true, roles: Role.where(name: %w[Admin Agent]), password: SecureRandom.hex(16)
)
admin.group_names_access_map = Group.all.to_h { |g| [g.name, ["full"]] }
admin.save!

# Email articles need a sender address on the group, and delivery must succeed: a failed
# delivery makes Zammad reopen the ticket. Mails go to the Mailpit sink (podmanize_compose.py).
outbound = { adapter: "smtp", options: { host: "mailpit", port: 1025, user: "", password: "",
                                          ssl: false, enable_starttls_auto: false } }
channel = Channel.where(area: "Email::Account").first || Channel.create!(
  area: "Email::Account", active: true, group_id: Group.first.id,
  options: { inbound: { adapter: "null", options: {} }, outbound: outbound }
)
channel.update!(options: channel.options.merge("outbound" => outbound.deep_stringify_keys))
address = EmailAddress.find_by(email: "support@example.com") ||
          EmailAddress.create!(name: "Support", email: "support@example.com", channel_id: channel.id, active: true)
Group.find_each { |g| g.update!(email_address_id: address.id) }

# the user attribute "Org user number" (the number a customer has in the customer's own organisation)
unless ObjectManager::Attribute.exists?(object_lookup_id: ObjectLookup.by_name("User"), name: "org_user_number")
  ObjectManager::Attribute.add(
    force: true, object: "User", name: "org_user_number", display: "Org user number",
    data_type: "input", data_option: { type: "text", maxlength: 60, null: true },
    active: true, editable: true, position: 1550,
    screens: { create: { "-all-" => { null: true } }, edit: { "-all-" => { null: true } }, view: { "-all-" => { shown: true } } },
    to_create: true, to_migrate: true, to_delete: false
  )
  ObjectManager::Attribute.migration_execute
end

token = Token.create!(action: "api", name: "seed", user_id: admin.id, persistent: true,
                      preferences: { permission: %w[admin ticket.agent] })
puts "ADMIN_TOKEN=#{token.token}"
