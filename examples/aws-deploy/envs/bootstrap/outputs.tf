output "state_bucket" {
  description = "Private versioned bucket for Terraform state. dev and prod use different keys in it."
  value       = aws_s3_bucket.state.bucket
}

output "plan_role_arn" {
  description = "Set this as the GitHub Actions variable AWS_PLAN_ROLE_ARN. It is not a secret."
  value       = module.github_oidc.plan_role_arn
}

output "oidc_provider_arn" {
  description = "GitHub OIDC provider. If the account already has one, import it or set create_oidc_provider = false."
  value       = module.github_oidc.oidc_provider_arn
}
