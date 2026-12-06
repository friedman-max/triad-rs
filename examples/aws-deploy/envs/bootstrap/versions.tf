# One-time bootstrap: the state bucket and the GitHub OIDC roles.
# State for this directory stays local (it creates the bucket the other environments use).
# Do not apply it until Justin has named the account and the bucket. terraform validate
# does not call AWS.
terraform {
  required_version = ">= 1.6"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
    tls = {
      source  = "hashicorp/tls"
      version = "~> 4.0"
    }
  }
}

provider "aws" {
  region = var.aws_region

  default_tags {
    tags = {
      Project   = "triad-bank"
      ManagedBy = "terraform"
      Stack     = "bootstrap"
    }
  }
}
